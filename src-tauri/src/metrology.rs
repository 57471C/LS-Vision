//! Optional caliper pass after a catalogue match.
//!
//! Settings > Capture stores `metrology` in `vision/config.local.json`. When
//! that switch is off, detection is unchanged. When it is on, each box that
//! resolved to a catalogue part (`matched_bom` or `wrong_part`) is cropped
//! from the full-resolution frame, measured, and given a `metrology` flag.
//! An unrecognized box is left alone. The flag does not change the two-pass
//! status, the BoM count, or the YOLO label file. Skip and result lines are
//! printed and returned so the operator console can show them.
//!
//! The crop is expanded by the saved margin, then OpenCV turns it grey,
//! thresholds it (Otsu or a fixed cutoff), keeps the largest external contour,
//! and fits a min-area rectangle. The long side is the length and the short
//! side is the diameter. Pixels become millimetres with the camera scale,
//! adjusted by the frame width the same way Measure does. The same rectangle's
//! two axes are stored as `spans` so the overlay can draw them. The contour,
//! the thresholds, and the millimetre conversion stay as they are.
//!
//! `measurementMethod` on the catalogue part selects bolt, nut, washer,
//! cable tie, or spring sizes. Expected millimetres come from the structured
//! catalogue fields. A Dimensions string is not parsed. `custom` and a missing
//! method keep the generic length and diameter. YOLO class index 3 is a label
//! and is not measured. Bolt head AF is stored when present and is not a gauge.
//! The global length and diameter tolerances still apply. The Ø symbol is only
//! used when the size is a diameter.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use opencv::core::{Mat, Point, Point2f, RotatedRect, Scalar, Vec3b, Vector};
use opencv::prelude::{MatExprTraitConst, MatTraitConst};

/// YOLO class index for a label. Those boxes are not measured.
const LABEL_CLASS: usize = 3;

const DEFAULT_MARGIN: f64 = 5.0;
const DEFAULT_FIXED: u8 = 128;
const DEFAULT_MIN_AREA: f64 = 200.0;
const DEFAULT_LENGTH_TOLERANCE: f64 = 1.5;
const DEFAULT_DIAMETER_TOLERANCE: f64 = 0.8;
const DEFAULT_USE_SAM: bool = true;
const DEFAULT_SAM_MASK_THRESHOLD: f32 = 0.0;
const DEFAULT_SAM_CONTOUR_EPSILON: f64 = 0.004;
/// A contour that fills the crop is the background, not the part.
const MAX_PART_FRACTION: f64 = 0.92;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ThresholdMode {
    Otsu,
    Fixed,
}

#[derive(Clone, Debug)]
pub(crate) struct MetrologySettings {
    pub enabled: bool,
    pub margin_percent: f64,
    pub mode: ThresholdMode,
    pub fixed_threshold: u8,
    pub min_contour_area_px: f64,
    pub length_tolerance_mm: f64,
    pub diameter_tolerance_mm: f64,
    pub use_sam: bool,
    pub sam_mask_threshold: f32,
    pub sam_contour_epsilon: f64,
}

impl MetrologySettings {
    fn disabled() -> Self {
        Self {
            enabled: false,
            margin_percent: DEFAULT_MARGIN,
            mode: ThresholdMode::Otsu,
            fixed_threshold: DEFAULT_FIXED,
            min_contour_area_px: DEFAULT_MIN_AREA,
            length_tolerance_mm: DEFAULT_LENGTH_TOLERANCE,
            diameter_tolerance_mm: DEFAULT_DIAMETER_TOLERANCE,
            use_sam: DEFAULT_USE_SAM,
            sam_mask_threshold: DEFAULT_SAM_MASK_THRESHOLD,
            sam_contour_epsilon: DEFAULT_SAM_CONTOUR_EPSILON,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MetrologyStatus {
    #[serde(rename = "pass")]
    Pass,
    #[serde(rename = "DIMENSION_MISMATCH")]
    DimensionMismatch,
}

/// One measured side of the min-area rectangle, in full-frame pixels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetrologySpan {
    pub kind: String,
    pub text: String,
    pub x1: f64,
    pub y1: f64,
    pub x2: f64,
    pub y2: f64,
}

/// Measured length and diameter for one matched box.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetrologyResult {
    pub status: MetrologyStatus,
    pub length_mm: f64,
    pub diameter_mm: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_length_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_diameter_mm: Option<f64>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub expected_label: String,
    /// Empty on a pass, so the mismatch badge is omitted.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Endpoints of the measured sides. Empty when the rectangle could not be read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<MetrologySpan>,
}

#[derive(Clone, Debug)]
pub(crate) struct BoxMeasure {
    pub bbox: [i32; 4],
    pub matched: bool,
    pub ic: String,
    /// YOLO class index. Class 3 is left unmeasured.
    pub class_id: usize,
    pub sam_outline: Option<Vec<[f64; 2]>>,
    pub sam_mask: Option<crate::sam::SamMaskCrop>,
}

pub(crate) fn is_label_class(class_id: usize) -> bool {
    class_id == LABEL_CLASS
}

pub(crate) fn has_camera_scale(document: Option<&Value>, frame_width: u32) -> bool {
    document
        .and_then(|doc| mm_per_px(doc, frame_width))
        .is_some()
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ExpectedSize {
    pub diameter_mm: Option<f64>,
    pub length_mm: Option<f64>,
    pub description: String,
}

struct CameraScale {
    mm_per_px: f64,
    width: f64,
    crop_w: f64,
}

pub(crate) fn settings_from(document: Option<&Value>) -> MetrologySettings {
    let Some(value) = document.and_then(|document| document.get("metrology")) else {
        return MetrologySettings::disabled();
    };
    parse_settings(value)
}

fn parse_settings(value: &Value) -> MetrologySettings {
    let Some(map) = value.as_object() else {
        return MetrologySettings::disabled();
    };
    let mode = map
        .get("thresholdMode")
        .and_then(Value::as_str)
        .map(|text| text.trim().to_ascii_lowercase());
    MetrologySettings {
        enabled: map.get("enabled").and_then(Value::as_bool).unwrap_or(false),
        margin_percent: clamp_number(map.get("marginPercent"), 0.0, 100.0, DEFAULT_MARGIN),
        mode: if mode.as_deref() == Some("fixed") {
            ThresholdMode::Fixed
        } else {
            ThresholdMode::Otsu
        },
        fixed_threshold: clamp_u8(map.get("fixedThreshold"), DEFAULT_FIXED),
        min_contour_area_px: clamp_number(
            map.get("minContourAreaPx"),
            0.0,
            1_000_000.0,
            DEFAULT_MIN_AREA,
        ),
        length_tolerance_mm: clamp_number(
            map.get("lengthToleranceMm"),
            0.0,
            1_000.0,
            DEFAULT_LENGTH_TOLERANCE,
        ),
        diameter_tolerance_mm: clamp_number(
            map.get("diameterToleranceMm"),
            0.0,
            1_000.0,
            DEFAULT_DIAMETER_TOLERANCE,
        ),
        use_sam: map
            .get("useSam")
            .and_then(Value::as_bool)
            .unwrap_or(DEFAULT_USE_SAM),
        sam_mask_threshold: clamp_number(
            map.get("samMaskThreshold"),
            -10.0,
            10.0,
            f64::from(DEFAULT_SAM_MASK_THRESHOLD),
        ) as f32,
        sam_contour_epsilon: clamp_number(
            map.get("samContourEpsilon"),
            0.0,
            0.1,
            DEFAULT_SAM_CONTOUR_EPSILON,
        ),
    }
}

fn clamp_number(value: Option<&Value>, min: f64, max: f64, fallback: f64) -> f64 {
    let Some(number) = value.and_then(Value::as_f64) else {
        return fallback;
    };
    if !number.is_finite() {
        return fallback;
    }
    number.clamp(min, max)
}

fn clamp_u8(value: Option<&Value>, fallback: u8) -> u8 {
    let Some(number) = value.and_then(Value::as_f64) else {
        return fallback;
    };
    if !number.is_finite() {
        return fallback;
    }
    let rounded = number.round();
    if !(0.0..=255.0).contains(&rounded) {
        return fallback;
    }
    rounded as u8
}

/// Expected millimetres from the structured catalogue fields. A Dimensions
/// string and a part description are not parsed. Diameter is the thread or
/// the outer diameter. Length is the length, or the height when that is the
/// recorded long size.
pub(crate) fn expected_from(method: &str, kind: &str, dimensions: &Value) -> ExpectedSize {
    let rules = crate::part_size::measurement_rules(dimensions);
    let pairs = crate::part_size::pairs(method, dimensions);
    // Washer thickness is the length rule, and it is not the long side of the
    // generic caliper. The washer gauge still reads that rule.
    let length_mm = match rules.length {
        crate::part_size::RuleSide::Ready(mm) if rules.length_key != Some("thicknessmm") => {
            Some(mm)
        }
        crate::part_size::RuleSide::Ready(_) | crate::part_size::RuleSide::Missing => None,
        crate::part_size::RuleSide::Unset => find_mm(&pairs, &["lengthmm", "heightmm"]),
    };
    let diameter_mm = match rules.diameter {
        crate::part_size::RuleSide::Ready(mm) => Some(mm),
        crate::part_size::RuleSide::Missing => None,
        crate::part_size::RuleSide::Unset => find_mm(&pairs, &["threadmm", "odmm"]),
    };
    ExpectedSize {
        diameter_mm,
        length_mm,
        description: crate::part_size::canonical(method, kind, dimensions),
    }
}

fn expected_label(expected: &ExpectedSize) -> String {
    if !expected.description.is_empty() {
        return expected.description.clone();
    }
    match (expected.diameter_mm, expected.length_mm) {
        (Some(diameter), Some(length)) => {
            format!("M{}x{}", compact_number(diameter), compact_number(length))
        }
        (None, Some(length)) => format!("{} mm", compact_number(length)),
        (Some(diameter), None) => format!("Ø{} mm", compact_number(diameter)),
        (None, None) if !expected.description.is_empty() => expected.description.clone(),
        (None, None) => String::new(),
    }
}

fn compact_number(value: f64) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 1e-6 {
        return format!("{}", rounded.round() as i64);
    }
    format!("{rounded:.2}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_string()
}

fn one_decimal(value: f64) -> String {
    format!("{value:.1}")
}

fn judge(
    length_mm: f64,
    diameter_mm: f64,
    expected: &ExpectedSize,
    length_tolerance: f64,
    diameter_tolerance: f64,
) -> MetrologyResult {
    let length_bad = expected
        .length_mm
        .is_some_and(|want| (length_mm - want).abs() > length_tolerance);
    let diameter_bad = expected
        .diameter_mm
        .is_some_and(|want| (diameter_mm - want).abs() > diameter_tolerance);
    let status = if length_bad || diameter_bad {
        MetrologyStatus::DimensionMismatch
    } else {
        MetrologyStatus::Pass
    };
    let label = expected_label(expected);
    let note = if status == MetrologyStatus::Pass {
        String::new()
    } else {
        let measured = if length_bad && diameter_bad {
            format!(
                "{} × {} mm",
                one_decimal(length_mm),
                one_decimal(diameter_mm)
            )
        } else if length_bad {
            format!("{} mm", one_decimal(length_mm))
        } else {
            format!("diameter {} mm", one_decimal(diameter_mm))
        };
        let expected_text = if label.is_empty() {
            "part".to_string()
        } else {
            label.clone()
        };
        format!("Expected {expected_text}, measured {measured}")
    };
    MetrologyResult {
        status,
        length_mm: (length_mm * 100.0).round() / 100.0,
        diameter_mm: (diameter_mm * 100.0).round() / 100.0,
        expected_length_mm: expected.length_mm,
        expected_diameter_mm: expected.diameter_mm,
        expected_label: label,
        note,
        spans: Vec::new(),
    }
}

fn read_scale(value: Option<&Value>) -> Option<CameraScale> {
    let map = value?.as_object()?;
    let mm_per_px = map.get("mmPerPx")?.as_f64()?;
    let width = map.get("width")?.as_f64()?;
    let height = map.get("height")?.as_f64()?;
    if !(mm_per_px.is_finite() && mm_per_px > 0.0 && mm_per_px <= 1000.0) {
        return None;
    }
    if !(width.is_finite() && (1.0..=20000.0).contains(&width)) {
        return None;
    }
    if !(height.is_finite() && (1.0..=20000.0).contains(&height)) {
        return None;
    }
    let crop_w = map
        .get("cropW")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite() && *value > 0.0 && *value <= 1.0)
        .unwrap_or(1.0);
    Some(CameraScale {
        mm_per_px,
        width,
        crop_w,
    })
}

fn scale_for(camera: &Map<String, Value>, index: i64) -> Option<CameraScale> {
    if let Some(by_index) = camera.get("byIndex").and_then(Value::as_object) {
        let key = index.to_string();
        if let Some(record) = by_index.get(&key) {
            return read_scale(record.get("scale"));
        }
    }
    let active = camera.get("index").and_then(Value::as_i64);
    if active == Some(index) {
        return read_scale(camera.get("scale"));
    }
    None
}

/// Millimetres per pixel of this frame. The stored factor belongs to the
/// image width it was drawn on, and is scaled when this frame is wider.
fn mm_per_px(document: &Value, frame_width: u32) -> Option<f64> {
    if frame_width == 0 {
        return None;
    }
    let camera = document.get("camera")?.as_object()?;
    let index = camera.get("index").and_then(Value::as_i64).unwrap_or(0);
    let scale = scale_for(camera, index)?;
    let active_crop_w = document
        .get("cropRoi")
        .and_then(crate::camera::parse_crop_roi)
        .map(|roi| roi.w)
        .unwrap_or(1.0);
    let mm = scale.mm_per_px * (scale.width / f64::from(frame_width)) * (active_crop_w / scale.crop_w);
    if mm.is_finite() && mm > 0.0 {
        Some(mm)
    } else {
        None
    }
}

/// Measure every catalogue match. Unrecognized boxes stay `None`.
/// A missing scale, or a missing OpenCV DLL, leaves every box unset.
#[cfg(test)]
pub(crate) fn measure_boxes(
    document: Option<&Value>,
    rgb: &[u8],
    width: u32,
    height: u32,
    boxes: &[BoxMeasure],
) -> Vec<Option<MetrologyResult>> {
    measure_report(document, rgb, width, height, boxes).0
}

/// Measure every catalogue match, plus the lines the operator console shows.
/// Metrology that is off, or a frame with no catalogue match, stays silent.
pub(crate) fn measure_report(
    document: Option<&Value>,
    rgb: &[u8],
    width: u32,
    height: u32,
    boxes: &[BoxMeasure],
) -> (Vec<Option<MetrologyResult>>, Vec<String>) {
    let settings = settings_from(document);
    if !settings.enabled || !boxes.iter().any(|item| item.matched) {
        return (vec![None; boxes.len()], Vec::new());
    }
    let Some(document) = document else {
        return (vec![None; boxes.len()], Vec::new());
    };
    let mut lines = Vec::new();
    let Some(mm) = mm_per_px(document, width) else {
        log_line(&mut lines, "metrology skipped: no camera scale");
        return (vec![None; boxes.len()], lines);
    };
    if !opencv_ready() {
        log_line(&mut lines, "metrology skipped: OpenCV is not available");
        return (vec![None; boxes.len()], lines);
    }
    let mut results = Vec::with_capacity(boxes.len());
    for item in boxes {
        if !item.matched {
            results.push(None);
            continue;
        }
        if item.class_id == LABEL_CLASS {
            log_line(
                &mut lines,
                format!("metrology {}: label class is not measured", item.ic),
            );
            results.push(None);
            continue;
        }
        let part = crate::catalogue::part_dimensions(&item.ic);
        let dimensions = part
            .as_ref()
            .map(|part| part.dimensions.clone())
            .unwrap_or(Value::Null);
        let method = part
            .as_ref()
            .map(|part| part.measurement_method.clone())
            .unwrap_or_default();
        let kind = part
            .as_ref()
            .map(|part| part.kind.clone())
            .unwrap_or_default();
        let tolerances = crate::catalogue::tolerances_for(&item.ic);
        let mut local = settings.clone();
        let (length_override, diameter_override) =
            generic_tolerance_overrides(&dimensions, &tolerances);
        if let Some(mm) = length_override {
            local.length_tolerance_mm = mm;
        }
        if let Some(mm) = diameter_override {
            local.diameter_tolerance_mm = mm;
        }
        let rules = crate::part_size::measurement_rules(&dimensions);
        let sam_method = sam_method_for(&method, &kind, &rules);
        let sam_result = if settings.use_sam && item.sam_outline.is_some() {
            if sam_method.is_empty() || sam_method == "custom" {
                let expected = expected_from(&method, &kind, &dimensions);
                measure_generic_from_sam(
                    item.sam_outline.as_deref(),
                    width,
                    height,
                    &local,
                    mm,
                    &expected,
                )
            } else {
                measure_method_from_sam(
                    item.sam_outline.as_deref(),
                    item.sam_mask.as_ref(),
                    width,
                    height,
                    &settings,
                    mm,
                    &dimensions,
                    sam_method,
                    &kind,
                    &tolerances,
                )
            }
        } else {
            None
        };
        let result = sam_result.or_else(|| {
            if method.is_empty() || method == "custom" {
                let expected = expected_from(&method, &kind, &dimensions);
                measure_rgb(rgb, width, height, item.bbox, &local, mm, &expected)
            } else {
                measure_method_for(
                    rgb,
                    width,
                    height,
                    item.bbox,
                    &settings,
                    mm,
                    "",
                    &dimensions,
                    &method,
                    &kind,
                    &tolerances,
                )
            }
        });
        match result {
            Some(result) => {
                let status = match result.status {
                    MetrologyStatus::Pass => "pass",
                    MetrologyStatus::DimensionMismatch => "DIMENSION_MISMATCH",
                };
                if method.is_empty() || method == "custom" {
                    log_line(
                        &mut lines,
                        format!(
                            "metrology {} {status} length {:.1} mm diameter {:.1} mm",
                            item.ic, result.length_mm, result.diameter_mm
                        ),
                    );
                } else {
                    log_line(
                        &mut lines,
                        format!(
                            "metrology {} {method} {status} length {:.1} mm diameter {:.1} mm",
                            item.ic, result.length_mm, result.diameter_mm
                        ),
                    );
                }
                results.push(Some(result));
            }
            None => {
                log_line(&mut lines, format!("metrology {}: no measurement", item.ic));
                results.push(None);
            }
        }
    }
    (results, lines)
}

fn log_line(lines: &mut Vec<String>, message: impl Into<String>) {
    let message = message.into();
    eprintln!("{message}");
    lines.push(message);
}

fn sam_method_for(
    method: &str,
    kind: &str,
    rules: &crate::part_size::MeasurementRules,
) -> &'static str {
    match method.trim().to_ascii_lowercase().as_str() {
        "bolt" => return "bolt",
        "nut" => return "nut",
        "washer" => return "washer",
        "cable_tie" | "cabletie" => return "cable_tie",
        "spring" => return "spring",
        _ => {}
    }
    let norm_kind: String = kind
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|ch| if ch == '-' || ch == ' ' { '_' } else { ch })
        .collect();
    if rules.diameter_key == Some("threadmm")
        || matches!(
            norm_kind.as_str(),
            "bolt"
                | "screw"
                | "hex_bolt"
                | "socket_bolt"
                | "cap_screw"
                | "set_screw"
                | "flange_bolt"
                | "carriage_bolt"
        )
    {
        return "bolt";
    }
    if rules.diameter_key == Some("afmm") || norm_kind == "nut" {
        return "nut";
    }
    if matches!(norm_kind.as_str(), "washer" | "spacer" | "crush_tube")
        || (rules.diameter_key == Some("odmm") && rules.length_key == Some("thicknessmm"))
    {
        return "washer";
    }
    if matches!(norm_kind.as_str(), "cable_tie" | "cabletie") {
        return "cable_tie";
    }
    if norm_kind == "spring" {
        return "spring";
    }
    ""
}

fn measure_generic_from_sam(
    sam_outline: Option<&[[f64; 2]]>,
    width: u32,
    height: u32,
    settings: &MetrologySettings,
    mm_per_px: f64,
    expected: &ExpectedSize,
) -> Option<MetrologyResult> {
    let outline = sam_outline?;
    let fill_crop = rasterize_outline_crop(outline, width, height)?;
    let hit = caliper_from_outline(
        outline,
        f64::from(fill_crop.origin_x),
        f64::from(fill_crop.origin_y),
        settings,
    )?;
    generic_from_sam_hit(hit, &fill_crop, mm_per_px, expected, settings)
}

fn clip_sam_gauges(
    gauges: &mut [Gauge],
    mask: &[u8],
    width: i32,
    height: i32,
    method: &str,
) {
    for gauge in gauges {
        if method == "washer" && gauge.kind == "inner_diameter" {
            continue;
        }
        let bridge_holes = method == "washer" && gauge.kind == "outer_diameter";
        if let Some(clipped) = clip_line_to_mask(mask, width, height, gauge.line, bridge_holes) {
            gauge.line = clipped;
        }
    }
}

fn measure_method_from_sam(
    sam_outline: Option<&[[f64; 2]]>,
    sam_mask: Option<&crate::sam::SamMaskCrop>,
    frame_w: u32,
    frame_h: u32,
    settings: &MetrologySettings,
    mm_per_px: f64,
    dimensions: &Value,
    method: &str,
    kind: &str,
    tolerances: &HashMap<String, f64>,
) -> Option<MetrologyResult> {
    if !(mm_per_px.is_finite() && mm_per_px > 0.0) {
        return None;
    }
    let outline = sam_outline?;
    let fill_crop = rasterize_outline_crop(outline, frame_w, frame_h)?;
    let pairs = named_sizes(method, dimensions);
    let rules = crate::part_size::measurement_rules(dimensions);
    let (origin_x, origin_y, gauges) = match method {
        "bolt" => {
            let ox = f64::from(fill_crop.origin_x);
            let oy = f64::from(fill_crop.origin_y);
            let hit = caliper_from_outline(outline, ox, oy, settings)?;
            let axes = axes_of(hit.rect)?;
            let mut gauges = sam_bolt_gauges_from_mask(
                &fill_crop.mask,
                fill_crop.width,
                fill_crop.height,
                &axes,
                &pairs,
                &rules,
            );
            if let Some(list) = gauges.as_mut() {
                clip_sam_gauges(list, &fill_crop.mask, fill_crop.width, fill_crop.height, method);
            }
            (ox, oy, gauges)
        }
        "washer" => {
            let crop = sam_mask.unwrap_or(&fill_crop);
            let ox = f64::from(crop.origin_x);
            let oy = f64::from(crop.origin_y);
            let hit = caliper_from_outline(outline, ox, oy, settings)?;
            let axes = axes_of(hit.rect)?;
            let mut gauges =
                washer_gauges_from_mask(&crop.mask, crop.width, crop.height, &axes, &pairs, &rules);
            if let Some(list) = gauges.as_mut() {
                clip_sam_gauges(list, &crop.mask, crop.width, crop.height, method);
            }
            (ox, oy, gauges)
        }
        "nut" | "cable_tie" | "spring" => {
            let ox = f64::from(fill_crop.origin_x);
            let oy = f64::from(fill_crop.origin_y);
            let hit = caliper_from_outline(outline, ox, oy, settings)?;
            let mut axes = axes_of(hit.rect)?;
            if let Some(fitted_long) = fit_axis_inside_mask(
                &fill_crop.mask,
                fill_crop.width,
                fill_crop.height,
                axes.long,
                axes.short,
                axes.short_px,
            ) {
                axes.long = fitted_long;
            }
            if let Some(fitted_short) = fit_axis_inside_mask(
                &fill_crop.mask,
                fill_crop.width,
                fill_crop.height,
                axes.short,
                axes.long,
                axes.long_px,
            ) {
                axes.short = fitted_short;
            }
            let gauges = match method {
                "nut" => Some(nut_gauges(&axes, &pairs, &rules)),
                "cable_tie" => Some(cable_gauges(&axes, &pairs, &rules)),
                "spring" => Some(spring_gauges(&axes, &pairs, &rules)),
                _ => None,
            };
            (ox, oy, gauges)
        }
        _ => (0.0, 0.0, None),
    };
    if let Some(gauges) = gauges {
        return result_from_gauges(
            &gauges,
            origin_x,
            origin_y,
            mm_per_px,
            &crate::part_size::canonical(method, kind, dimensions),
            settings,
            &pairs,
            tolerances,
        );
    }
    let hit = caliper_from_outline(
        outline,
        f64::from(fill_crop.origin_x),
        f64::from(fill_crop.origin_y),
        settings,
    )?;
    let mut local = settings.clone();
    let (length_override, diameter_override) = generic_tolerance_overrides(dimensions, tolerances);
    if let Some(mm) = length_override {
        local.length_tolerance_mm = mm;
    }
    if let Some(mm) = diameter_override {
        local.diameter_tolerance_mm = mm;
    }
    generic_from_sam_hit(
        hit,
        &fill_crop,
        mm_per_px,
        &expected_from(method, kind, dimensions),
        &local,
    )
}

fn generic_from_sam_hit(
    hit: CaliperHit,
    fill_crop: &crate::sam::SamMaskCrop,
    mm_per_px: f64,
    expected: &ExpectedSize,
    settings: &MetrologySettings,
) -> Option<MetrologyResult> {
    let length_mm = hit.length_px * mm_per_px;
    let diameter_mm = hit.diameter_px * mm_per_px;
    if !length_mm.is_finite() || !diameter_mm.is_finite() {
        return None;
    }
    let mut result = judge(
        length_mm,
        diameter_mm,
        expected,
        settings.length_tolerance_mm,
        settings.diameter_tolerance_mm,
    );
    let axes = axes_of(hit.rect)?;
    let length_line = fit_axis_inside_mask(
        &fill_crop.mask,
        fill_crop.width,
        fill_crop.height,
        axes.long,
        axes.short,
        axes.short_px,
    )
    .unwrap_or(axes.long);
    let diameter_line = fit_axis_inside_mask(
        &fill_crop.mask,
        fill_crop.width,
        fill_crop.height,
        axes.short,
        axes.long,
        axes.long_px,
    )
    .unwrap_or(axes.short);
    let origin_x = f64::from(fill_crop.origin_x);
    let origin_y = f64::from(fill_crop.origin_y);
    if let Some(span) = make_span(
        "length",
        &format!("{} mm", one_decimal(result.length_mm)),
        (
            length_line[0],
            length_line[1],
            length_line[2],
            length_line[3],
        ),
        origin_x,
        origin_y,
    ) {
        result.spans.push(span);
    }
    if let Some(span) = make_span(
        "diameter",
        &format!("Ø {} mm", one_decimal(result.diameter_mm)),
        (
            diameter_line[0],
            diameter_line[1],
            diameter_line[2],
            diameter_line[3],
        ),
        origin_x,
        origin_y,
    ) {
        result.spans.push(span);
    }
    Some(result)
}

pub(crate) fn measure_rgb(
    rgb: &[u8],
    width: u32,
    height: u32,
    bbox: [i32; 4],
    settings: &MetrologySettings,
    mm_per_px: f64,
    expected: &ExpectedSize,
) -> Option<MetrologyResult> {
    if !(mm_per_px.is_finite() && mm_per_px > 0.0) {
        return None;
    }
    let (x1, y1, x2, y2) = expanded_box(bbox, settings.margin_percent, width, height)?;
    let (crop, crop_w, crop_h) = crop_rgb(rgb, width, height, x1, y1, x2, y2)?;
    let hit = caliper(&crop, crop_w, crop_h, settings)
        .map_err(|err| eprintln!("metrology: {err}"))
        .ok()?;
    generic_from_hit(
        hit,
        f64::from(x1),
        f64::from(y1),
        mm_per_px,
        expected,
        settings,
    )
}

fn generic_from_hit(
    hit: CaliperHit,
    origin_x: f64,
    origin_y: f64,
    mm_per_px: f64,
    expected: &ExpectedSize,
    settings: &MetrologySettings,
) -> Option<MetrologyResult> {
    let length_mm = hit.length_px * mm_per_px;
    let diameter_mm = hit.diameter_px * mm_per_px;
    if !length_mm.is_finite() || !diameter_mm.is_finite() {
        return None;
    }
    let mut result = judge(
        length_mm,
        diameter_mm,
        expected,
        settings.length_tolerance_mm,
        settings.diameter_tolerance_mm,
    );
    result.spans = spans_from_rect(
        hit.rect,
        origin_x,
        origin_y,
        result.length_mm,
        result.diameter_mm,
    );
    Some(result)
}

struct Axes {
    long: [f64; 4],
    short: [f64; 4],
    long_px: f64,
    short_px: f64,
}

struct Gauge {
    kind: &'static str,
    px: f64,
    expected: Option<f64>,
    diameter: bool,
    ignored: bool,
    line: [f64; 4],
}

/// Measure one matched box with the catalogue method. `custom` is not passed
/// here. A method that cannot read its sizes falls back to the generic caliper.
#[cfg(test)]
fn measure_method(
    rgb: &[u8],
    width: u32,
    height: u32,
    bbox: [i32; 4],
    settings: &MetrologySettings,
    mm_per_px: f64,
    description: &str,
    dimensions: &Value,
    method: &str,
) -> Option<MetrologyResult> {
    measure_method_for(
        rgb,
        width,
        height,
        bbox,
        settings,
        mm_per_px,
        description,
        dimensions,
        method,
        "",
        &HashMap::new(),
    )
}

fn measure_method_for(
    rgb: &[u8],
    width: u32,
    height: u32,
    bbox: [i32; 4],
    settings: &MetrologySettings,
    mm_per_px: f64,
    _description: &str,
    dimensions: &Value,
    method: &str,
    kind: &str,
    tolerances: &HashMap<String, f64>,
) -> Option<MetrologyResult> {
    if !(mm_per_px.is_finite() && mm_per_px > 0.0) {
        return None;
    }
    let (x1, y1, x2, y2) = expanded_box(bbox, settings.margin_percent, width, height)?;
    let (crop, crop_w, crop_h) = crop_rgb(rgb, width, height, x1, y1, x2, y2)?;
    let hit = caliper(&crop, crop_w, crop_h, settings)
        .map_err(|err| eprintln!("metrology: {err}"))
        .ok()?;
    let axes = axes_of(hit.rect)?;
    let pairs = named_sizes(method, dimensions);
    let rules = crate::part_size::measurement_rules(dimensions);
    let gauges = match method {
        "bolt" => bolt_gauges(&crop, crop_w, crop_h, settings, &axes, &pairs, &rules),
        "nut" => Some(nut_gauges(&axes, &pairs, &rules)),
        "washer" => washer_gauges(&crop, crop_w, crop_h, settings, &axes, &pairs, &rules),
        "cable_tie" => Some(cable_gauges(&axes, &pairs, &rules)),
        "spring" => Some(spring_gauges(&axes, &pairs, &rules)),
        _ => None,
    };
    let origin_x = f64::from(x1);
    let origin_y = f64::from(y1);
    if let Some(gauges) = gauges {
        return result_from_gauges(
            &gauges,
            origin_x,
            origin_y,
            mm_per_px,
            &crate::part_size::canonical(method, kind, dimensions),
            settings,
            &pairs,
            tolerances,
        );
    }
    let mut local = settings.clone();
    let (length_override, diameter_override) = generic_tolerance_overrides(dimensions, tolerances);
    if let Some(mm) = length_override {
        local.length_tolerance_mm = mm;
    }
    if let Some(mm) = diameter_override {
        local.diameter_tolerance_mm = mm;
    }
    generic_from_hit(
        hit,
        origin_x,
        origin_y,
        mm_per_px,
        &expected_from(method, kind, dimensions),
        &local,
    )
}

fn axes_of(rect: RotatedRect) -> Option<Axes> {
    let mut corners = [Point2f::new(0.0, 0.0); 4];
    if rect.points(&mut corners).is_err() {
        return None;
    }
    let width_line = line_array(midline(corners[0], corners[1], corners[2], corners[3]));
    let height_line = line_array(midline(corners[1], corners[2], corners[3], corners[0]));
    let width = f64::from(rect.size.width);
    let height = f64::from(rect.size.height);
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return None;
    }
    if width >= height {
        Some(Axes {
            long: width_line,
            short: height_line,
            long_px: width,
            short_px: height,
        })
    } else {
        Some(Axes {
            long: height_line,
            short: width_line,
            long_px: height,
            short_px: width,
        })
    }
}

fn line_array(line: (f64, f64, f64, f64)) -> [f64; 4] {
    [line.0, line.1, line.2, line.3]
}

fn line_len(line: [f64; 4]) -> f64 {
    let dx = line[2] - line[0];
    let dy = line[3] - line[1];
    (dx * dx + dy * dy).sqrt()
}

fn named_sizes(method: &str, dimensions: &Value) -> Vec<(String, f64)> {
    crate::part_size::pairs(method, dimensions)
}

fn rule_or(
    side: crate::part_size::RuleSide,
    pairs: &[(String, f64)],
    aliases: &[&str],
) -> Option<f64> {
    match side {
        crate::part_size::RuleSide::Ready(mm) => Some(mm),
        crate::part_size::RuleSide::Missing => None,
        crate::part_size::RuleSide::Unset => find_mm(pairs, aliases),
    }
}

fn find_mm(pairs: &[(String, f64)], keys: &[&str]) -> Option<f64> {
    for key in keys {
        if let Some((_, number)) = pairs.iter().find(|(name, _)| name == key) {
            return Some(*number);
        }
    }
    None
}

fn bolt_gauges(
    rgb: &[u8],
    width: i32,
    height: i32,
    settings: &MetrologySettings,
    axes: &Axes,
    pairs: &[(String, f64)],
    rules: &crate::part_size::MeasurementRules,
) -> Option<Vec<Gauge>> {
    let mask = part_mask(rgb, width, height, settings).ok()?;
    bolt_gauges_from_mask(&mask, width, height, axes, pairs, rules)
}

fn bolt_split_into_gauges(
    split: BoltSplit,
    pairs: &[(String, f64)],
    rules: &crate::part_size::MeasurementRules,
) -> Vec<Gauge> {
    let length = rule_or(
        rules.length,
        pairs,
        &[
            "lengthunderhead",
            "underheadlength",
            "shanklength",
            "griplength",
            "length",
            "lengthmm",
            "len",
            "l",
        ],
    );
    let diameter = rule_or(
        rules.diameter,
        pairs,
        &[
            "threadmm",
            "threaddiameter",
            "threaddia",
            "nominaldiameter",
            "diameter",
            "diametermm",
            "dia",
        ],
    );
    vec![
        Gauge {
            kind: "length_under_head",
            px: split.under_px,
            expected: length,
            diameter: false,
            ignored: false,
            line: split.length_line,
        },
        Gauge {
            kind: "thread_diameter",
            px: split.thread_px,
            expected: diameter,
            diameter: true,
            ignored: false,
            line: split.diameter_line,
        },
    ]
}

fn bolt_gauges_from_mask(
    mask: &[u8],
    width: i32,
    height: i32,
    axes: &Axes,
    pairs: &[(String, f64)],
    rules: &crate::part_size::MeasurementRules,
) -> Option<Vec<Gauge>> {
    let stations = width_profile(mask, width, height, axes);
    let split = bolt_split(&stations, axes)?;
    Some(bolt_split_into_gauges(split, pairs, rules))
}

fn sam_bolt_gauges_from_mask(
    mask: &[u8],
    width: i32,
    height: i32,
    axes: &Axes,
    pairs: &[(String, f64)],
    rules: &crate::part_size::MeasurementRules,
) -> Option<Vec<Gauge>> {
    let stations = width_profile(mask, width, height, axes);
    let split = sam_bolt_split(&stations, axes).or_else(|| sam_shank_fallback(&stations, axes))?;
    Some(bolt_split_into_gauges(split, pairs, rules))
}

struct Station {
    t: f64,
    width: f64,
    offset: f64,
}

struct BoltSplit {
    under_px: f64,
    thread_px: f64,
    length_line: [f64; 4],
    diameter_line: [f64; 4],
}

fn width_profile(mask: &[u8], width: i32, height: i32, axes: &Axes) -> Vec<Station> {
    let long_len = line_len(axes.long);
    let short_len = line_len(axes.short);
    if long_len < 2.0 || short_len < 1.0 {
        return Vec::new();
    }
    let steps_along = (long_len.round() as usize).clamp(24, 400);
    let step_unit_x = (axes.short[2] - axes.short[0]) / short_len;
    let step_unit_y = (axes.short[3] - axes.short[1]) / short_len;
    let reach = (axes.short_px * 0.5 + 4.0).ceil() as i32;
    let mut stations = Vec::with_capacity(steps_along + 1);
    for index in 0..=steps_along {
        let t = index as f64 / steps_along as f64;
        let center_x = axes.long[0] + (axes.long[2] - axes.long[0]) * t;
        let center_y = axes.long[1] + (axes.long[3] - axes.long[1]) * t;
        let mut min_step: Option<i32> = None;
        let mut max_step: Option<i32> = None;
        for step in -reach..=reach {
            let x = center_x + step_unit_x * f64::from(step);
            let y = center_y + step_unit_y * f64::from(step);
            if mask_on(mask, width, height, x, y) {
                min_step = Some(min_step.map_or(step, |have| have.min(step)));
                max_step = Some(max_step.map_or(step, |have| have.max(step)));
            }
        }
        let (Some(min_step), Some(max_step)) = (min_step, max_step) else {
            stations.push(Station {
                t,
                width: 0.0,
                offset: 0.0,
            });
            continue;
        };
        stations.push(Station {
            t,
            width: f64::from(max_step - min_step) + 1.0,
            offset: f64::from(max_step + min_step) * 0.5,
        });
    }
    stations
}

fn bolt_split(stations: &[Station], axes: &Axes) -> Option<BoltSplit> {
    let active: Vec<&Station> = stations.iter().filter(|item| item.width > 2.0).collect();
    if active.len() < 8 {
        return None;
    }
    let mut widths: Vec<f64> = active.iter().map(|item| item.width).collect();
    widths.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let narrow = widths[widths.len() * 30 / 100];
    let wide = widths[(widths.len() * 90 / 100).min(widths.len() - 1)];
    if !(narrow > 1.0 && wide >= narrow * 1.45) {
        return None;
    }
    let cut = narrow * 1.35;
    let from_start = mean_side(&active, true) >= mean_side(&active, false);
    let boundary = head_boundary(&active, cut, from_start)?;
    let start_t = active.first()?.t;
    let end_t = active.last()?.t;
    let span = (end_t - start_t).abs();
    if span < 1e-6 {
        return None;
    }
    let boundary_t = active[boundary].t;
    let head_span = if from_start {
        boundary_t - start_t
    } else {
        end_t - boundary_t
    };
    let fraction = head_span / span;
    if !(0.06..=0.55).contains(&fraction) {
        return None;
    }
    let mut shank_widths = Vec::new();
    let mut shank_offsets = Vec::new();
    for (index, station) in active.iter().enumerate() {
        let on_shank = if from_start {
            index > boundary
        } else {
            index < boundary
        };
        if on_shank {
            shank_widths.push(station.width);
            shank_offsets.push(station.offset);
        }
    }
    if shank_widths.is_empty() {
        return None;
    }
    shank_widths
        .sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    shank_offsets
        .sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let thread_px = shank_widths[shank_widths.len() / 2];
    let offset = shank_offsets[shank_offsets.len() / 2];
    if thread_px < 1.0 {
        return None;
    }
    let under_px = axes.long_px * (span - head_span) / span;
    if under_px < 1.0 {
        return None;
    }
    let (t_near, t_far) = if from_start {
        (boundary_t, end_t)
    } else {
        (start_t, boundary_t)
    };
    let length_line = [
        point_on(axes, t_near, offset).0,
        point_on(axes, t_near, offset).1,
        point_on(axes, t_far, offset).0,
        point_on(axes, t_far, offset).1,
    ];
    let mid_t = (t_near + t_far) * 0.5;
    let center = point_on(axes, mid_t, offset);
    let short_len = line_len(axes.short);
    let unit_x = (axes.short[2] - axes.short[0]) / short_len;
    let unit_y = (axes.short[3] - axes.short[1]) / short_len;
    let half = thread_px * 0.5;
    let diameter_line = [
        center.0 - unit_x * half,
        center.1 - unit_y * half,
        center.0 + unit_x * half,
        center.1 + unit_y * half,
    ];
    Some(BoltSplit {
        under_px,
        thread_px,
        length_line,
        diameter_line,
    })
}

fn build_bolt_split(
    axes: &Axes,
    t_near: f64,
    t_far: f64,
    offset: f64,
    thread_px: f64,
    under_px: f64,
) -> Option<BoltSplit> {
    if thread_px < 1.0 || under_px < 1.0 {
        return None;
    }
    let length_line = [
        point_on(axes, t_near, offset).0,
        point_on(axes, t_near, offset).1,
        point_on(axes, t_far, offset).0,
        point_on(axes, t_far, offset).1,
    ];
    let mid_t = (t_near + t_far) * 0.5;
    let center = point_on(axes, mid_t, offset);
    let short_len = line_len(axes.short);
    if short_len < 1e-6 {
        return None;
    }
    let unit_x = (axes.short[2] - axes.short[0]) / short_len;
    let unit_y = (axes.short[3] - axes.short[1]) / short_len;
    let half = thread_px * 0.5;
    let diameter_line = [
        center.0 - unit_x * half,
        center.1 - unit_y * half,
        center.0 + unit_x * half,
        center.1 + unit_y * half,
    ];
    Some(BoltSplit {
        under_px,
        thread_px,
        length_line,
        diameter_line,
    })
}

fn sam_bolt_split(stations: &[Station], axes: &Axes) -> Option<BoltSplit> {
    let active: Vec<&Station> = stations.iter().filter(|item| item.width > 2.0).collect();
    if active.len() < 8 {
        return None;
    }
    let mut widths: Vec<f64> = active.iter().map(|item| item.width).collect();
    widths.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let narrow = widths[widths.len() * 30 / 100];
    let wide = widths[(widths.len() * 95 / 100).min(widths.len() - 1)];
    if !(narrow > 1.0 && wide >= narrow * 1.25) {
        return None;
    }
    let cut = (narrow + (wide - narrow) * 0.45).max(narrow * 1.18);
    let from_start = mean_side(&active, true) >= mean_side(&active, false);
    let boundary = head_boundary(&active, cut, from_start)?;
    let start_t = active.first()?.t;
    let end_t = active.last()?.t;
    let span = (end_t - start_t).abs();
    if span < 1e-6 {
        return None;
    }
    let boundary_t = active[boundary].t;
    let head_span = if from_start {
        boundary_t - start_t
    } else {
        end_t - boundary_t
    };
    let fraction = head_span / span;
    if !(0.04..=0.55).contains(&fraction) {
        return None;
    }
    let mut shank_widths = Vec::new();
    let mut shank_offsets = Vec::new();
    for (index, station) in active.iter().enumerate() {
        let on_shank = if from_start {
            index > boundary
        } else {
            index < boundary
        };
        if on_shank {
            shank_widths.push(station.width);
            shank_offsets.push(station.offset);
        }
    }
    if shank_widths.is_empty() {
        return None;
    }
    shank_widths
        .sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    shank_offsets
        .sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let thread_px = shank_widths[shank_widths.len() / 2];
    let offset = shank_offsets[shank_offsets.len() / 2];
    let under_px = axes.long_px * (span - head_span) / span;
    let (t_near, t_far) = if from_start {
        (boundary_t, end_t)
    } else {
        (start_t, boundary_t)
    };
    build_bolt_split(axes, t_near, t_far, offset, thread_px, under_px)
}

fn sam_shank_fallback(stations: &[Station], axes: &Axes) -> Option<BoltSplit> {
    let active: Vec<&Station> = stations.iter().filter(|item| item.width > 2.0).collect();
    if active.len() < 8 {
        return None;
    }
    let lo = active.len() / 5;
    let hi = (active.len() * 4 / 5).max(lo + 1).min(active.len());
    let mut widths: Vec<f64> = active[lo..hi].iter().map(|item| item.width).collect();
    let mut offsets: Vec<f64> = active[lo..hi].iter().map(|item| item.offset).collect();
    widths.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    offsets.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let thread_px = widths[widths.len() / 2];
    let offset = offsets[offsets.len() / 2];
    let t_near = active.first()?.t;
    let t_far = active.last()?.t;
    build_bolt_split(axes, t_near, t_far, offset, thread_px, axes.long_px)
}

fn mean_side(stations: &[&Station], from_start: bool) -> f64 {
    let count = ((stations.len() as f64) * 0.18).ceil().max(1.0) as usize;
    let count = count.min(stations.len());
    let slice = if from_start {
        &stations[..count]
    } else {
        &stations[stations.len() - count..]
    };
    slice.iter().map(|item| item.width).sum::<f64>() / count as f64
}

fn head_boundary(stations: &[&Station], cut: f64, from_start: bool) -> Option<usize> {
    let mut last_head = None;
    let mut gap = 0_u32;
    let order: Vec<usize> = if from_start {
        (0..stations.len()).collect()
    } else {
        (0..stations.len()).rev().collect()
    };
    for index in order {
        if stations[index].width > cut {
            last_head = Some(index);
            gap = 0;
        } else if last_head.is_some() {
            gap += 1;
            if gap > 2 {
                break;
            }
        }
    }
    last_head
}

fn point_on(axes: &Axes, t: f64, offset: f64) -> (f64, f64) {
    let short_len = line_len(axes.short).max(1.0);
    let unit_x = (axes.short[2] - axes.short[0]) / short_len;
    let unit_y = (axes.short[3] - axes.short[1]) / short_len;
    let x = axes.long[0] + (axes.long[2] - axes.long[0]) * t + unit_x * offset;
    let y = axes.long[1] + (axes.long[3] - axes.long[1]) * t + unit_y * offset;
    (x, y)
}

fn nut_gauges(
    axes: &Axes,
    pairs: &[(String, f64)],
    rules: &crate::part_size::MeasurementRules,
) -> Vec<Gauge> {
    let expected = rule_or(
        rules.diameter,
        pairs,
        &["afmm", "acrossflats", "widthacrossflats", "af", "flats"],
    );
    vec![Gauge {
        kind: "across_flats",
        px: axes.short_px,
        expected,
        diameter: false,
        ignored: false,
        line: axes.short,
    }]
}

fn washer_gauges(
    rgb: &[u8],
    width: i32,
    height: i32,
    settings: &MetrologySettings,
    axes: &Axes,
    pairs: &[(String, f64)],
    rules: &crate::part_size::MeasurementRules,
) -> Option<Vec<Gauge>> {
    let mask = part_mask(rgb, width, height, settings).ok()?;
    washer_gauges_from_mask(&mask, width, height, axes, pairs, rules)
}

fn washer_gauges_from_mask(
    mask: &[u8],
    width: i32,
    height: i32,
    axes: &Axes,
    pairs: &[(String, f64)],
    rules: &crate::part_size::MeasurementRules,
) -> Option<Vec<Gauge>> {
    let long = scan_axis(mask, width, height, axes.long)?;
    let short = scan_axis(mask, width, height, axes.short)?;
    let aspect = axes.long_px / axes.short_px.max(1.0);
    let (od_px, id_px, thickness_px) = if aspect < 1.35 {
        let od = (long.outer + short.outer) * 0.5;
        let id = match (long.gap, short.gap) {
            (Some(left), Some(right)) => Some((left + right) * 0.5),
            (Some(left), None) => Some(left),
            (None, Some(right)) => Some(right),
            (None, None) => None,
        };
        (od, id, None)
    } else {
        (long.outer, long.gap, Some(short.outer))
    };
    if od_px < 1.0 {
        return None;
    }
    let od_expected = rule_or(
        rules.diameter,
        pairs,
        &[
            "odmm",
            "outerdiameter",
            "od",
            "outsidediameter",
            "diameter",
            "diametermm",
            "dia",
        ],
    );
    let id_expected = find_mm(pairs, &["idmm", "innerdiameter", "id", "insidediameter"]);
    let thickness_expected = rule_or(
        rules.length,
        pairs,
        &["thicknessmm", "thickness", "thk", "height", "heightmm", "h"],
    );
    let mut gauges = vec![Gauge {
        kind: "outer_diameter",
        px: od_px,
        expected: od_expected,
        diameter: true,
        ignored: false,
        line: centered_line(axes.long, od_px),
    }];
    if let Some(id_px) = id_px {
        if id_px > 1.0 {
            gauges.push(Gauge {
                kind: "inner_diameter",
                px: id_px,
                expected: id_expected,
                diameter: true,
                ignored: false,
                line: centered_line(axes.long, id_px),
            });
        }
    }
    if let Some(thickness_px) = thickness_px {
        if thickness_px > 1.0 {
            gauges.push(Gauge {
                kind: "thickness",
                px: thickness_px,
                expected: thickness_expected,
                diameter: false,
                ignored: true,
                line: centered_line(axes.short, thickness_px),
            });
        }
    }
    Some(gauges)
}

struct AxisScan {
    outer: f64,
    gap: Option<f64>,
}

fn scan_axis(mask: &[u8], width: i32, height: i32, line: [f64; 4]) -> Option<AxisScan> {
    let len = line_len(line);
    if len < 2.0 {
        return None;
    }
    let steps = len.round().max(2.0) as usize;
    let step = len / steps as f64;
    let mut runs: Vec<(f64, f64)> = Vec::new();
    let mut run_start: Option<usize> = None;
    for index in 0..=steps {
        let t = index as f64 / steps as f64;
        let x = line[0] + (line[2] - line[0]) * t;
        let y = line[1] + (line[3] - line[1]) * t;
        let on = mask_on(mask, width, height, x, y);
        if on && run_start.is_none() {
            run_start = Some(index);
        }
        if !on {
            if let Some(start) = run_start.take() {
                runs.push((start as f64 * step, index as f64 * step));
            }
        }
    }
    if let Some(start) = run_start {
        runs.push((start as f64 * step, (steps as f64 + 1.0) * step));
    }
    let first = runs.first()?;
    let last = runs.last()?;
    let outer = last.1 - first.0;
    if outer < 1.0 {
        return None;
    }
    let mut gap: f64 = 0.0;
    for pair in runs.windows(2) {
        gap = gap.max(pair[1].0 - pair[0].1);
    }
    Some(AxisScan {
        outer,
        gap: if gap > 1.0 { Some(gap) } else { None },
    })
}

fn cable_gauges(
    axes: &Axes,
    pairs: &[(String, f64)],
    rules: &crate::part_size::MeasurementRules,
) -> Vec<Gauge> {
    let length = rule_or(
        rules.length,
        pairs,
        &[
            "length",
            "totallength",
            "overalllength",
            "lengthmm",
            "len",
            "l",
        ],
    );
    let width = rule_or(
        rules.diameter,
        pairs,
        &["widthmm", "strapwidth", "width", "bandwidth"],
    );
    vec![
        Gauge {
            kind: "length",
            px: axes.long_px,
            expected: length,
            diameter: false,
            ignored: false,
            line: axes.long,
        },
        Gauge {
            kind: "width",
            px: axes.short_px,
            expected: width,
            diameter: false,
            ignored: false,
            line: axes.short,
        },
    ]
}

fn spring_gauges(
    axes: &Axes,
    pairs: &[(String, f64)],
    rules: &crate::part_size::MeasurementRules,
) -> Vec<Gauge> {
    let height = rule_or(
        rules.length,
        pairs,
        &[
            "freeheight",
            "height",
            "heightmm",
            "h",
            "length",
            "lengthmm",
            "len",
            "l",
        ],
    );
    let diameter = rule_or(
        rules.diameter,
        pairs,
        &[
            "odmm",
            "outerdiameter",
            "coildiameter",
            "od",
            "diameter",
            "diametermm",
            "dia",
        ],
    );
    let height_is_long = match (height, diameter) {
        (Some(height), Some(diameter)) => height >= diameter,
        _ => true,
    };
    let (height_px, height_line, diameter_px, diameter_line) = if height_is_long {
        (axes.long_px, axes.long, axes.short_px, axes.short)
    } else {
        (axes.short_px, axes.short, axes.long_px, axes.long)
    };
    vec![
        Gauge {
            kind: "free_height",
            px: height_px,
            expected: height,
            diameter: false,
            ignored: false,
            line: height_line,
        },
        Gauge {
            kind: "coil_diameter",
            px: diameter_px,
            expected: diameter,
            diameter: true,
            ignored: false,
            line: diameter_line,
        },
    ]
}

fn centered_line(line: [f64; 4], length_px: f64) -> [f64; 4] {
    let len = line_len(line);
    if len < 1.0 || !length_px.is_finite() {
        return line;
    }
    let center_x = (line[0] + line[2]) * 0.5;
    let center_y = (line[1] + line[3]) * 0.5;
    let unit_x = (line[2] - line[0]) / len;
    let unit_y = (line[3] - line[1]) / len;
    let half = length_px * 0.5;
    [
        center_x - unit_x * half,
        center_y - unit_y * half,
        center_x + unit_x * half,
        center_y + unit_y * half,
    ]
}

fn generic_tolerance_overrides(
    dimensions: &Value,
    tolerances: &HashMap<String, f64>,
) -> (Option<f64>, Option<f64>) {
    let rules = crate::part_size::measurement_rules(dimensions);
    let pairs = crate::part_size::pairs("", dimensions);
    let length = if rules.length == crate::part_size::RuleSide::Unset {
        ["lengthmm", "heightmm"]
            .into_iter()
            .find(|key| pairs.iter().any(|(name, _)| name == key))
            .and_then(|key| tolerances.get(key).copied())
    } else {
        rules
            .length_key
            .and_then(|key| tolerances.get(key).copied())
    };
    let diameter = if rules.diameter == crate::part_size::RuleSide::Unset {
        ["threadmm", "odmm"]
            .into_iter()
            .find(|key| pairs.iter().any(|(name, _)| name == key))
            .and_then(|key| tolerances.get(key).copied())
    } else {
        rules
            .diameter_key
            .and_then(|key| tolerances.get(key).copied())
    };
    (length, diameter)
}

fn picked_tolerance(
    pairs: &[(String, f64)],
    keys: &[&str],
    tolerances: &HashMap<String, f64>,
) -> Option<f64> {
    let key = keys
        .iter()
        .copied()
        .find(|key| pairs.iter().any(|(name, _)| name == key))?;
    tolerances.get(key).copied()
}

fn tolerance_keys(kind: &str) -> &'static [&'static str] {
    match kind {
        "length_under_head" => &[
            "lengthunderhead",
            "underheadlength",
            "shanklength",
            "griplength",
            "length",
            "lengthmm",
            "len",
            "l",
        ],
        "thread_diameter" => &[
            "threadmm",
            "threaddiameter",
            "threaddia",
            "nominaldiameter",
            "diameter",
            "diametermm",
            "dia",
        ],
        "across_flats" => &["afmm", "acrossflats", "widthacrossflats", "af", "flats"],
        "outer_diameter" => &[
            "odmm",
            "outerdiameter",
            "od",
            "outsidediameter",
            "diameter",
            "diametermm",
            "dia",
        ],
        "inner_diameter" => &["idmm", "innerdiameter", "id", "insidediameter"],
        "thickness" => &["thicknessmm", "thickness", "thk", "height", "heightmm", "h"],
        "length" => &[
            "length",
            "totallength",
            "overalllength",
            "lengthmm",
            "len",
            "l",
        ],
        "width" => &["widthmm", "strapwidth", "width", "bandwidth"],
        "free_height" => &[
            "freeheight",
            "height",
            "heightmm",
            "h",
            "length",
            "lengthmm",
            "len",
            "l",
        ],
        "coil_diameter" => &[
            "odmm",
            "outerdiameter",
            "coildiameter",
            "od",
            "diameter",
            "diametermm",
            "dia",
        ],
        _ => &[],
    }
}

fn result_from_gauges(
    gauges: &[Gauge],
    origin_x: f64,
    origin_y: f64,
    mm_per_px: f64,
    label: &str,
    settings: &MetrologySettings,
    pairs: &[(String, f64)],
    tolerances: &HashMap<String, f64>,
) -> Option<MetrologyResult> {
    if gauges.is_empty() {
        return None;
    }
    let mut bad = Vec::new();
    for gauge in gauges {
        if gauge.ignored {
            continue;
        }
        let Some(want) = gauge.expected else {
            continue;
        };
        let measured = gauge.px * mm_per_px;
        if !measured.is_finite() {
            return None;
        }
        let tolerance = picked_tolerance(pairs, tolerance_keys(gauge.kind), tolerances)
            .unwrap_or(if gauge.diameter {
                settings.diameter_tolerance_mm
            } else {
                settings.length_tolerance_mm
            });
        if (measured - want).abs() > tolerance {
            bad.push(gauge);
        }
    }
    let status = if bad.is_empty() {
        MetrologyStatus::Pass
    } else {
        MetrologyStatus::DimensionMismatch
    };
    let note = if status == MetrologyStatus::Pass {
        String::new()
    } else {
        let measured = bad
            .iter()
            .map(|gauge| {
                format!(
                    "{} {}",
                    gauge_name(gauge.kind),
                    gauge_text(gauge, mm_per_px)
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        let expected_text = if label.is_empty() {
            "part".to_string()
        } else {
            label.to_string()
        };
        format!("Expected {expected_text}, measured {measured}")
    };
    let (length_mm, expected_length_mm) = primary_linear(gauges, mm_per_px);
    let (diameter_mm, expected_diameter_mm) = primary_diameter(gauges, mm_per_px);
    let mut spans = Vec::new();
    for gauge in gauges {
        let line = (gauge.line[0], gauge.line[1], gauge.line[2], gauge.line[3]);
        if let Some(span) = make_span(
            gauge.kind,
            &gauge_text(gauge, mm_per_px),
            line,
            origin_x,
            origin_y,
        ) {
            spans.push(span);
        }
    }
    Some(MetrologyResult {
        status,
        length_mm,
        diameter_mm,
        expected_length_mm,
        expected_diameter_mm,
        expected_label: label.to_string(),
        note,
        spans,
    })
}

fn primary_linear(gauges: &[Gauge], mm_per_px: f64) -> (f64, Option<f64>) {
    let compared = gauges
        .iter()
        .find(|gauge| !gauge.diameter && !gauge.ignored);
    let gauge = compared.or_else(|| gauges.iter().find(|gauge| !gauge.diameter));
    match gauge {
        Some(gauge) => (
            round_mm(gauge.px * mm_per_px),
            if gauge.ignored { None } else { gauge.expected },
        ),
        None => (0.0, None),
    }
}

fn primary_diameter(gauges: &[Gauge], mm_per_px: f64) -> (f64, Option<f64>) {
    match gauges.iter().find(|gauge| gauge.diameter && !gauge.ignored) {
        Some(gauge) => (round_mm(gauge.px * mm_per_px), gauge.expected),
        None => (0.0, None),
    }
}

fn round_mm(value: f64) -> f64 {
    if !value.is_finite() {
        return 0.0;
    }
    (value * 100.0).round() / 100.0
}

fn gauge_text(gauge: &Gauge, mm_per_px: f64) -> String {
    let measured = round_mm(gauge.px * mm_per_px);
    if gauge.diameter {
        format!("Ø {} mm", one_decimal(measured))
    } else {
        format!("{} mm", one_decimal(measured))
    }
}

fn gauge_name(kind: &str) -> &str {
    match kind {
        "length_under_head" => "length under head",
        "thread_diameter" => "thread diameter",
        "across_flats" => "across flats",
        "outer_diameter" => "OD",
        "inner_diameter" => "ID",
        "thickness" => "thickness",
        "width" => "strap width",
        "free_height" => "free height",
        "coil_diameter" => "coil diameter",
        "length" => "length",
        _ => kind,
    }
}

fn part_mask(
    rgb: &[u8],
    width: i32,
    height: i32,
    settings: &MetrologySettings,
) -> Result<Vec<u8>, String> {
    let color = Mat::new_rows_cols_with_bytes::<Vec3b>(height, width, rgb)
        .map_err(|err| err.to_string())?;
    let mut gray = Mat::default();
    opencv::imgproc::cvt_color_def(&color, &mut gray, opencv::imgproc::COLOR_RGB2GRAY)
        .map_err(|err| err.to_string())?;
    let image_area = f64::from(width) * f64::from(height);
    let mut best_area = 0.0;
    let mut best_mask = None;
    for invert in [false, true] {
        let flags = threshold_flags(settings.mode, invert);
        let cutoff = match settings.mode {
            ThresholdMode::Otsu => 0.0,
            ThresholdMode::Fixed => f64::from(settings.fixed_threshold),
        };
        let mut binary = Mat::default();
        opencv::imgproc::threshold(&gray, &mut binary, cutoff, 255.0, flags)
            .map_err(|err| err.to_string())?;
        let mut contours: Vector<Vector<Point>> = Vector::new();
        opencv::imgproc::find_contours(
            &binary,
            &mut contours,
            opencv::imgproc::RETR_EXTERNAL,
            opencv::imgproc::CHAIN_APPROX_SIMPLE,
            Point::new(0, 0),
        )
        .map_err(|err| err.to_string())?;
        let mut area_here = 0.0;
        for index in 0..contours.len() {
            let contour = contours.get(index).map_err(|err| err.to_string())?;
            let area = opencv::imgproc::contour_area(&contour, false)
                .map_err(|err| err.to_string())?
                .abs();
            if area < settings.min_contour_area_px {
                continue;
            }
            if image_area > 0.0 && area > image_area * MAX_PART_FRACTION {
                continue;
            }
            if area > area_here {
                area_here = area;
            }
        }
        if area_here > best_area {
            best_area = area_here;
            best_mask = Some(mask_bytes(&binary)?);
        }
    }
    best_mask.ok_or_else(|| "no contour".to_string())
}

fn mask_bytes(binary: &Mat) -> Result<Vec<u8>, String> {
    let rows = binary.rows();
    let cols = binary.cols();
    let mut out = vec![0_u8; (rows as usize).saturating_mul(cols as usize)];
    for row in 0..rows {
        for col in 0..cols {
            let pixel = *binary
                .at_2d::<u8>(row, col)
                .map_err(|err| err.to_string())?;
            if pixel > 0 {
                out[(row * cols + col) as usize] = 1;
            }
        }
    }
    Ok(out)
}

fn mask_on(mask: &[u8], width: i32, height: i32, x: f64, y: f64) -> bool {
    if !x.is_finite() || !y.is_finite() || width < 1 || height < 1 {
        return false;
    }
    let col = x.round() as i32;
    let row = y.round() as i32;
    if col < 0 || row < 0 || col >= width || row >= height {
        return false;
    }
    mask[(row * width + col) as usize] > 0
}

fn expanded_box(
    bbox: [i32; 4],
    margin_percent: f64,
    width: u32,
    height: u32,
) -> Option<(i32, i32, i32, i32)> {
    let x1 = bbox[0].min(bbox[2]);
    let y1 = bbox[1].min(bbox[3]);
    let x2 = bbox[0].max(bbox[2]);
    let y2 = bbox[1].max(bbox[3]);
    if x2 <= x1 || y2 <= y1 {
        return None;
    }
    let grow_x = f64::from(x2 - x1) * margin_percent / 100.0;
    let grow_y = f64::from(y2 - y1) * margin_percent / 100.0;
    let frame_w = width as i32;
    let frame_h = height as i32;
    let left = (f64::from(x1) - grow_x).floor() as i32;
    let top = (f64::from(y1) - grow_y).floor() as i32;
    let right = (f64::from(x2) + grow_x).ceil() as i32;
    let bottom = (f64::from(y2) + grow_y).ceil() as i32;
    let left = left.clamp(0, frame_w);
    let top = top.clamp(0, frame_h);
    let right = right.clamp(0, frame_w);
    let bottom = bottom.clamp(0, frame_h);
    if right - left < 2 || bottom - top < 2 {
        return None;
    }
    Some((left, top, right, bottom))
}

fn crop_rgb(
    rgb: &[u8],
    width: u32,
    height: u32,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
) -> Option<(Vec<u8>, i32, i32)> {
    let frame_w = width as i32;
    let frame_h = height as i32;
    if x1 < 0 || y1 < 0 || x2 > frame_w || y2 > frame_h || x2 <= x1 || y2 <= y1 {
        return None;
    }
    let crop_w = x2 - x1;
    let crop_h = y2 - y1;
    let row_bytes = (crop_w as usize).checked_mul(3)?;
    let mut out = vec![0_u8; row_bytes.checked_mul(crop_h as usize)?];
    let stride = (width as usize).checked_mul(3)?;
    for row in 0..crop_h {
        let src = ((y1 + row) as usize)
            .checked_mul(stride)?
            .checked_add((x1 as usize).checked_mul(3)?)?;
        let dst = (row as usize).checked_mul(row_bytes)?;
        out[dst..dst + row_bytes].copy_from_slice(rgb.get(src..src + row_bytes)?);
    }
    Some((out, crop_w, crop_h))
}

struct CaliperHit {
    length_px: f64,
    diameter_px: f64,
    rect: RotatedRect,
}

fn caliper_from_outline(
    outline: &[[f64; 2]],
    origin_x: f64,
    origin_y: f64,
    settings: &MetrologySettings,
) -> Option<CaliperHit> {
    if outline.len() < 3 {
        return None;
    }
    let mut contour: Vector<Point2f> = Vector::with_capacity(outline.len());
    for &[x, y] in outline {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        contour.push(Point2f::new((x - origin_x) as f32, (y - origin_y) as f32));
    }
    let area = opencv::imgproc::contour_area(&contour, false).ok()?.abs();
    if area < settings.min_contour_area_px {
        return None;
    }
    let rect = opencv::imgproc::min_area_rect(&contour).ok()?;
    let (side_a, side_b) = rect_sides(&rect).ok()?;
    if side_a < 1.0 || side_b < 1.0 {
        return None;
    }
    Some(CaliperHit {
        length_px: side_a.max(side_b),
        diameter_px: side_a.min(side_b),
        rect,
    })
}

fn rasterize_outline_crop(
    outline: &[[f64; 2]],
    frame_w: u32,
    frame_h: u32,
) -> Option<crate::sam::SamMaskCrop> {
    if outline.len() < 3 || frame_w == 0 || frame_h == 0 {
        return None;
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &[x, y] in outline {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let fw = frame_w as i32;
    let fh = frame_h as i32;
    let origin_x = (min_x.floor() as i32 - 2).clamp(0, fw);
    let origin_y = (min_y.floor() as i32 - 2).clamp(0, fh);
    let end_x = (max_x.ceil() as i32 + 2).clamp(0, fw);
    let end_y = (max_y.ceil() as i32 + 2).clamp(0, fh);
    let width = end_x - origin_x;
    let height = end_y - origin_y;
    if width < 2 || height < 2 {
        return None;
    }
    let mut poly: Vector<Point> = Vector::with_capacity(outline.len());
    for &[x, y] in outline {
        poly.push(Point::new(
            (x - f64::from(origin_x)).round() as i32,
            (y - f64::from(origin_y)).round() as i32,
        ));
    }
    let mut polys: Vector<Vector<Point>> = Vector::new();
    polys.push(poly);
    let mut canvas = Mat::zeros(height, width, opencv::core::CV_8UC1)
        .ok()?
        .to_mat()
        .ok()?;
    opencv::imgproc::fill_poly(
        &mut canvas,
        &polys,
        Scalar::all(255.0),
        opencv::imgproc::LINE_8,
        0,
        Point::new(0, 0),
    )
    .ok()?;
    let mask = mask_bytes(&canvas).ok()?;
    Some(crate::sam::SamMaskCrop {
        origin_x,
        origin_y,
        width,
        height,
        mask,
    })
}

fn clip_line_to_mask(
    mask: &[u8],
    width: i32,
    height: i32,
    line: [f64; 4],
    bridge_holes: bool,
) -> Option<[f64; 4]> {
    let len = line_len(line);
    if !len.is_finite() || len < 1.0 || width < 1 || height < 1 {
        return None;
    }
    let steps = (len.round() as usize).clamp(4, 600);
    let dx = line[2] - line[0];
    let dy = line[3] - line[1];
    if bridge_holes {
        let mut first: Option<(f64, f64)> = None;
        let mut last: Option<(f64, f64)> = None;
        for step in 0..=steps {
            let t = step as f64 / steps as f64;
            let x = line[0] + dx * t;
            let y = line[1] + dy * t;
            if mask_on(mask, width, height, x, y) {
                if first.is_none() {
                    first = Some((x, y));
                }
                last = Some((x, y));
            }
        }
        let (a, b) = (first?, last?);
        let seg = [a.0, a.1, b.0, b.1];
        return (line_len(seg) >= 1.0).then_some(seg);
    }
    let mut best: Option<(f64, [f64; 4])> = None;
    let mut run_start: Option<(f64, f64)> = None;
    let mut run_prev = (0.0, 0.0);
    for step in 0..=steps {
        let t = step as f64 / steps as f64;
        let x = line[0] + dx * t;
        let y = line[1] + dy * t;
        if mask_on(mask, width, height, x, y) {
            if run_start.is_none() {
                run_start = Some((x, y));
            }
            run_prev = (x, y);
        } else if let Some(start) = run_start.take() {
            let seg = [start.0, start.1, run_prev.0, run_prev.1];
            let seg_len = line_len(seg);
            if seg_len >= 1.0 && best.as_ref().is_none_or(|(have, _)| seg_len > *have) {
                best = Some((seg_len, seg));
            }
        }
    }
    if let Some(start) = run_start {
        let seg = [start.0, start.1, run_prev.0, run_prev.1];
        let seg_len = line_len(seg);
        if seg_len >= 1.0 && best.as_ref().is_none_or(|(have, _)| seg_len > *have) {
            best = Some((seg_len, seg));
        }
    }
    best.map(|(_, seg)| seg)
}

fn fit_axis_inside_mask(
    mask: &[u8],
    width: i32,
    height: i32,
    axis: [f64; 4],
    perp: [f64; 4],
    perp_span: f64,
) -> Option<[f64; 4]> {
    let perp_len = line_len(perp);
    if !perp_len.is_finite() || perp_len < 1e-6 || !perp_span.is_finite() || perp_span < 1.0 {
        return clip_line_to_mask(mask, width, height, axis, false);
    }
    let ux = (perp[2] - perp[0]) / perp_len;
    let uy = (perp[3] - perp[1]) / perp_len;
    let half = perp_span * 0.5;
    let n_half = (half.ceil() as usize).clamp(1, 120);
    let mut best: Option<(f64, f64, [f64; 4])> = None;
    for k in -(n_half as isize)..=(n_half as isize) {
        let d = half * (k as f64) / (n_half as f64);
        let shifted = [
            axis[0] + ux * d,
            axis[1] + uy * d,
            axis[2] + ux * d,
            axis[3] + uy * d,
        ];
        let Some(clipped) = clip_line_to_mask(mask, width, height, shifted, false) else {
            continue;
        };
        let seg_len = line_len(clipped);
        let replace = match best {
            None => true,
            Some((best_len, best_d, _)) => {
                seg_len > best_len + 1.5
                    || ((seg_len - best_len).abs() <= 1.5 && d.abs() < best_d.abs())
            }
        };
        if replace {
            best = Some((seg_len, d, clipped));
        }
    }
    best.map(|(_, _, seg)| seg)
}

fn caliper(
    rgb: &[u8],
    width: i32,
    height: i32,
    settings: &MetrologySettings,
) -> Result<CaliperHit, String> {
    let color = Mat::new_rows_cols_with_bytes::<Vec3b>(height, width, rgb)
        .map_err(|err| err.to_string())?;
    let mut gray = Mat::default();
    opencv::imgproc::cvt_color_def(&color, &mut gray, opencv::imgproc::COLOR_RGB2GRAY)
        .map_err(|err| err.to_string())?;
    let mut best: Option<(f64, Vector<Point>)> = None;
    for invert in [false, true] {
        let flags = threshold_flags(settings.mode, invert);
        let cutoff = match settings.mode {
            ThresholdMode::Otsu => 0.0,
            ThresholdMode::Fixed => f64::from(settings.fixed_threshold),
        };
        let mut binary = Mat::default();
        opencv::imgproc::threshold(&gray, &mut binary, cutoff, 255.0, flags)
            .map_err(|err| err.to_string())?;
        let mut contours: Vector<Vector<Point>> = Vector::new();
        opencv::imgproc::find_contours(
            &binary,
            &mut contours,
            opencv::imgproc::RETR_EXTERNAL,
            opencv::imgproc::CHAIN_APPROX_SIMPLE,
            Point::new(0, 0),
        )
        .map_err(|err| err.to_string())?;
        let image_area = f64::from(width) * f64::from(height);
        for index in 0..contours.len() {
            let contour = contours.get(index).map_err(|err| err.to_string())?;
            let area = opencv::imgproc::contour_area(&contour, false)
                .map_err(|err| err.to_string())?
                .abs();
            if area < settings.min_contour_area_px {
                continue;
            }
            if image_area > 0.0 && area > image_area * MAX_PART_FRACTION {
                continue;
            }
            if best.as_ref().is_none_or(|(have, _)| area > *have) {
                best = Some((area, contour));
            }
        }
    }
    let (_, contour) = best.ok_or_else(|| "no contour".to_string())?;
    let rect = opencv::imgproc::min_area_rect(&contour).map_err(|err| err.to_string())?;
    let (side_a, side_b) = rect_sides(&rect)?;
    if side_a < 1.0 || side_b < 1.0 {
        return Err("contour is too small".to_string());
    }
    Ok(CaliperHit {
        length_px: side_a.max(side_b),
        diameter_px: side_a.min(side_b),
        rect,
    })
}

fn threshold_flags(mode: ThresholdMode, invert: bool) -> i32 {
    let base = if invert {
        opencv::imgproc::THRESH_BINARY_INV
    } else {
        opencv::imgproc::THRESH_BINARY
    };
    if mode == ThresholdMode::Otsu {
        base | opencv::imgproc::THRESH_OTSU
    } else {
        base
    }
}

fn rect_sides(rect: &RotatedRect) -> Result<(f64, f64), String> {
    let width = f64::from(rect.size.width);
    let height = f64::from(rect.size.height);
    if !width.is_finite() || !height.is_finite() {
        return Err("min-area rect is empty".to_string());
    }
    Ok((width, height))
}

/// The two centre-lines of the min-area rectangle, shifted into the full frame.
/// Length is the longer side. Diameter is the shorter side. This does not
/// change which side was measured.
fn spans_from_rect(
    rect: RotatedRect,
    origin_x: f64,
    origin_y: f64,
    length_mm: f64,
    diameter_mm: f64,
) -> Vec<MetrologySpan> {
    let mut corners = [Point2f::new(0.0, 0.0); 4];
    if rect.points(&mut corners).is_err() {
        return Vec::new();
    }
    let width_line = midline(corners[0], corners[1], corners[2], corners[3]);
    let height_line = midline(corners[1], corners[2], corners[3], corners[0]);
    let width = f64::from(rect.size.width);
    let height = f64::from(rect.size.height);
    if !width.is_finite() || !height.is_finite() {
        return Vec::new();
    }
    let (length_line, diameter_line) = if width >= height {
        (width_line, height_line)
    } else {
        (height_line, width_line)
    };
    let mut spans = Vec::new();
    if let Some(span) = make_span(
        "length",
        &format!("{} mm", one_decimal(length_mm)),
        length_line,
        origin_x,
        origin_y,
    ) {
        spans.push(span);
    }
    if let Some(span) = make_span(
        "diameter",
        &format!("Ø {} mm", one_decimal(diameter_mm)),
        diameter_line,
        origin_x,
        origin_y,
    ) {
        spans.push(span);
    }
    spans
}

fn midline(a: Point2f, b: Point2f, c: Point2f, d: Point2f) -> (f64, f64, f64, f64) {
    (
        (f64::from(a.x) + f64::from(b.x)) * 0.5,
        (f64::from(a.y) + f64::from(b.y)) * 0.5,
        (f64::from(c.x) + f64::from(d.x)) * 0.5,
        (f64::from(c.y) + f64::from(d.y)) * 0.5,
    )
}

fn make_span(
    kind: &str,
    text: &str,
    line: (f64, f64, f64, f64),
    origin_x: f64,
    origin_y: f64,
) -> Option<MetrologySpan> {
    let (x1, y1, x2, y2) = line;
    let points = [x1 + origin_x, y1 + origin_y, x2 + origin_x, y2 + origin_y];
    if points.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let dx = points[2] - points[0];
    let dy = points[3] - points[1];
    if dx * dx + dy * dy < 1.0 {
        return None;
    }
    Some(MetrologySpan {
        kind: kind.to_string(),
        text: text.to_string(),
        x1: round2(points[0]),
        y1: round2(points[1]),
        x2: round2(points[2]),
        y2: round2(points[3]),
    })
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

fn opencv_ready() -> bool {
    let Some(name) = option_env!("LS_VISION_OPENCV_DLL") else {
        return true;
    };
    if name.is_empty() {
        return true;
    }
    // The installer places the DLL beside the exe. A full path still loads when
    // the process search path does not include that directory.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let beside = dir.join(name);
            if beside.is_file() && library_loads_path(&beside) {
                return true;
            }
        }
    }
    library_loads(name)
}

fn library_loads(name: &str) -> bool {
    library_loads_os(std::ffi::OsStr::new(name))
}

fn library_loads_path(path: &std::path::Path) -> bool {
    library_loads_os(path.as_os_str())
}

fn library_loads_os(name: &std::ffi::OsStr) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::Win32::Foundation::FreeLibrary;
        use windows::Win32::System::LibraryLoader::LoadLibraryW;
        use windows::core::PCWSTR;

        let wide: Vec<u16> = name.encode_wide().chain(std::iter::once(0)).collect();
        unsafe {
            let Ok(module) = LoadLibraryW(PCWSTR(wide.as_ptr())) else {
                return false;
            };
            let _ = FreeLibrary(module);
            true
        }
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn white_on_black(width: u32, height: u32, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
        let mut data = vec![0_u8; (width * height * 3) as usize];
        for row in y..y + h {
            for col in x..x + w {
                let index = ((row * width + col) * 3) as usize;
                data[index] = 255;
                data[index + 1] = 255;
                data[index + 2] = 255;
            }
        }
        data
    }

    fn sample_settings(mode: ThresholdMode) -> MetrologySettings {
        MetrologySettings {
            enabled: true,
            margin_percent: 5.0,
            mode,
            fixed_threshold: 128,
            min_contour_area_px: 200.0,
            length_tolerance_mm: 0.5,
            diameter_tolerance_mm: 0.5,
            use_sam: true,
            sam_mask_threshold: 0.0,
            sam_contour_epsilon: 0.004,
        }
    }

    #[test]
    fn missing_settings_stay_off() {
        let settings = settings_from(None);
        assert!(!settings.enabled);
        assert_eq!(settings.margin_percent, 5.0);
        assert_eq!(settings.mode, ThresholdMode::Otsu);
        assert_eq!(settings.fixed_threshold, 128);
        assert_eq!(settings.min_contour_area_px, 200.0);
        assert_eq!(settings.length_tolerance_mm, 1.5);
        assert_eq!(settings.diameter_tolerance_mm, 0.8);
    }

    #[test]
    fn saved_settings_are_clamped() {
        let settings = settings_from(Some(&json!({
            "metrology": {
                "enabled": true,
                "marginPercent": 250,
                "thresholdMode": "Fixed",
                "fixedThreshold": 400,
                "minContourAreaPx": -4,
                "lengthToleranceMm": 2.25,
                "diameterToleranceMm": 0.8
            }
        })));
        assert!(settings.enabled);
        assert_eq!(settings.margin_percent, 100.0);
        assert_eq!(settings.mode, ThresholdMode::Fixed);
        assert_eq!(settings.fixed_threshold, 128);
        assert_eq!(settings.min_contour_area_px, 0.0);
        assert_eq!(settings.length_tolerance_mm, 2.25);
    }

    #[test]
    fn catalogue_size_reads_m6x40() {
        let from_object = expected_from("bolt", "", &json!({ "diameterMm": 6, "lengthMm": 40 }));
        assert_eq!(from_object.diameter_mm, Some(6.0));
        assert_eq!(from_object.length_mm, Some(40.0));
        assert_eq!(expected_label(&from_object), "M6x40");

        let from_text = expected_from("", "", &json!("M6x40"));
        assert_eq!(from_text.diameter_mm, None);
        assert_eq!(from_text.length_mm, None);
        assert!(expected_label(&from_text).is_empty());

        let from_description = expected_from("", "", &Value::Null);
        assert_eq!(from_description.diameter_mm, None);
        assert_eq!(from_description.length_mm, None);
        assert!(expected_label(&from_description).is_empty());

        let from_list = expected_from(
            "",
            "other",
            &json!([{ "name": "h", "mm": 8.35 }, { "name": "OD", "mm": 22 }]),
        );
        assert_eq!(from_list.diameter_mm, Some(22.0));
        assert_eq!(from_list.length_mm, Some(8.35));
    }

    #[test]
    fn measurement_rules_choose_the_expected_sides() {
        let bolt = expected_from(
            "",
            "bolt",
            &json!({
                "thread": "M6",
                "thread_mm": 6.0,
                "length_mm": 30.0,
                "af_mm": 10.0,
                "length_rule": "length_mm",
                "diameter_rule": "thread"
            }),
        );
        assert_eq!(bolt.length_mm, Some(30.0));
        assert_eq!(bolt.diameter_mm, Some(6.0));
        assert_eq!(expected_label(&bolt), "M6x30");

        let nut = expected_from(
            "",
            "nut",
            &json!({
                "af_mm": 13.0,
                "height_mm": 7.85,
                "od_mm": 99.0,
                "length_rule": "height_mm",
                "diameter_rule": "af_mm"
            }),
        );
        assert_eq!(nut.diameter_mm, Some(13.0));
        assert_eq!(nut.length_mm, Some(7.85));
        assert_eq!(expected_label(&nut), "AF: 13mm, H: 7.85mm");

        let washer = expected_from(
            "",
            "washer",
            &json!({
                "od_mm": 25.4,
                "id_mm": 9.8,
                "thickness_mm": 3.1,
                "length_rule": "thickness_mm",
                "diameter_rule": "od_mm"
            }),
        );
        assert_eq!(washer.diameter_mm, Some(25.4));
        assert_eq!(washer.length_mm, None);
        assert_eq!(expected_label(&washer), "25.4 × 9.8 × 3.1 mm");
    }

    #[test]
    fn mismatch_note_names_the_expected_size() {
        let expected = expected_from("", "", &json!({ "diameterMm": 6, "lengthMm": 40 }));
        let result = judge(25.2, 6.0, &expected, 1.5, 0.8);
        assert_eq!(result.status, MetrologyStatus::DimensionMismatch);
        assert_eq!(result.note, "Expected M6x40, measured 25.2 mm");
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(value["status"], "DIMENSION_MISMATCH");

        let pass = judge(40.1, 6.2, &expected, 1.5, 0.8);
        assert_eq!(pass.status, MetrologyStatus::Pass);
        assert!(pass.note.is_empty());
        assert!(pass.spans.is_empty());
        let value = serde_json::to_value(&pass).unwrap();
        assert!(value.get("note").is_none());
        assert!(value.get("spans").is_none());
    }

    #[test]
    fn scale_follows_the_active_camera_width() {
        let document = json!({
            "camera": {
                "index": 1,
                "scale": { "mmPerPx": 0.5, "width": 1000, "height": 800 },
                "byIndex": {
                    "1": {
                        "scale": { "mmPerPx": 0.2, "width": 2000, "height": 1000 }
                    }
                }
            }
        });
        let mm = mm_per_px(&document, 4000).unwrap();
        assert!((mm - 0.1).abs() < 1e-9);
    }

    #[test]
    fn disabled_and_unrecognized_boxes_are_not_measured() {
        let document = json!({
            "metrology": { "enabled": false },
            "camera": {
                "index": 0,
                "scale": { "mmPerPx": 0.1, "width": 200, "height": 120 }
            }
        });
        let boxes = vec![BoxMeasure {
            bbox: [10, 10, 40, 40],
            matched: true,
            ic: "FAST-1".to_string(),
            class_id: 0,
            sam_outline: None,
            sam_mask: None,
        }];
        let skipped = measure_boxes(Some(&document), &[0, 0, 0], 1, 1, &boxes);
        assert!(skipped.iter().all(|item| item.is_none()));

        let mut on = document;
        on["metrology"]["enabled"] = json!(true);
        let mixed = vec![
            BoxMeasure {
                bbox: [10, 10, 40, 40],
                matched: false,
                ic: String::new(),
                class_id: 0,
                sam_outline: None,
                sam_mask: None,
            },
            BoxMeasure {
                bbox: [10, 10, 40, 40],
                matched: false,
                ic: "unknown".to_string(),
                class_id: 0,
                sam_outline: None,
                sam_mask: None,
            },
        ];
        let results = measure_boxes(Some(&on), &[0, 0, 0], 1, 1, &mixed);
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|item| item.is_none()));
    }

    #[test]
    fn a_white_rectangle_matches_its_catalogue_size() {
        let width = 220_u32;
        let height = 140_u32;
        let rgb = white_on_black(width, height, 40, 50, 100, 30);
        let expected = expected_from("bolt", "", &json!({ "diameterMm": 3, "lengthMm": 10 }));
        let result = measure_rgb(
            &rgb,
            width,
            height,
            [40, 50, 140, 80],
            &sample_settings(ThresholdMode::Otsu),
            0.1,
            &expected,
        )
        .expect("rectangle");
        assert_eq!(result.status, MetrologyStatus::Pass);
        assert!(result.note.is_empty());
        assert!(
            (result.length_mm - 10.0).abs() < 0.5,
            "{}",
            result.length_mm
        );
        assert!(
            (result.diameter_mm - 3.0).abs() < 0.5,
            "{}",
            result.diameter_mm
        );
        let length_span = result
            .spans
            .iter()
            .find(|span| span.kind == "length")
            .expect("length span");
        let diameter_span = result
            .spans
            .iter()
            .find(|span| span.kind == "diameter")
            .expect("diameter span");
        assert_eq!(
            length_span.text,
            format!("{} mm", one_decimal(result.length_mm))
        );
        assert!(diameter_span.text.starts_with("Ø "));
        assert!(diameter_span.text.ends_with(" mm"));
        let length_dx = length_span.x2 - length_span.x1;
        let length_dy = length_span.y2 - length_span.y1;
        let diameter_dx = diameter_span.x2 - diameter_span.x1;
        let diameter_dy = diameter_span.y2 - diameter_span.y1;
        assert!(
            length_dx.abs() > 80.0 && length_dy.abs() < 5.0,
            "length line {length_dx},{length_dy}"
        );
        assert!(
            diameter_dy.abs() > 20.0 && diameter_dx.abs() < 5.0,
            "diameter line {diameter_dx},{diameter_dy}"
        );
        let dot = length_dx * diameter_dx + length_dy * diameter_dy;
        let lengths = (length_dx * length_dx + length_dy * length_dy).sqrt()
            * (diameter_dx * diameter_dx + diameter_dy * diameter_dy).sqrt();
        assert!((dot / lengths).abs() < 0.15, "axes are not perpendicular");
        let mid_x = (length_span.x1 + length_span.x2) / 2.0;
        let mid_y = (length_span.y1 + length_span.y2) / 2.0;
        assert!((mid_x - 90.0).abs() < 8.0 && (mid_y - 65.0).abs() < 8.0);

        let fixed = measure_rgb(
            &rgb,
            width,
            height,
            [40, 50, 140, 80],
            &sample_settings(ThresholdMode::Fixed),
            0.1,
            &expected,
        )
        .expect("fixed threshold");
        assert_eq!(fixed.status, MetrologyStatus::Pass);
    }

    #[test]
    fn a_short_rectangle_is_a_dimension_mismatch() {
        let width = 220_u32;
        let height = 140_u32;
        let rgb = white_on_black(width, height, 40, 50, 100, 30);
        let expected = expected_from("", "", &json!({ "diameterMm": 6, "lengthMm": 40 }));
        let mut settings = sample_settings(ThresholdMode::Otsu);
        settings.length_tolerance_mm = 1.5;
        settings.diameter_tolerance_mm = 0.8;
        let result = measure_rgb(
            &rgb,
            width,
            height,
            [40, 50, 140, 80],
            &settings,
            0.1,
            &expected,
        )
        .expect("mismatch");
        assert_eq!(result.status, MetrologyStatus::DimensionMismatch);
        assert!(
            result.note.starts_with("Expected M6x40, measured "),
            "{}",
            result.note
        );
        assert!(result.note.contains("mm"));
        assert_eq!(result.spans.len(), 2);
        assert!(
            result
                .spans
                .iter()
                .any(|span| span.kind == "diameter" && span.text.starts_with("Ø "))
        );
    }

    #[test]
    fn a_speck_below_the_minimum_area_is_ignored() {
        let rgb = white_on_black(80, 80, 30, 30, 8, 8);
        let result = measure_rgb(
            &rgb,
            80,
            80,
            [28, 28, 40, 40],
            &sample_settings(ThresholdMode::Otsu),
            0.1,
            &ExpectedSize::default(),
        );
        assert!(result.is_none());
    }

    #[test]
    fn measure_boxes_skips_an_unrecognized_neighbour() {
        let width = 220_u32;
        let height = 140_u32;
        let rgb = white_on_black(width, height, 40, 50, 100, 30);
        let document = json!({
            "metrology": {
                "enabled": true,
                "marginPercent": 5,
                "thresholdMode": "otsu",
                "fixedThreshold": 128,
                "minContourAreaPx": 200,
                "lengthToleranceMm": 0.5,
                "diameterToleranceMm": 0.5
            },
            "camera": {
                "index": 0,
                "byIndex": {
                    "0": {
                        "scale": { "mmPerPx": 0.1, "width": width, "height": height }
                    }
                }
            }
        });
        let boxes = vec![
            BoxMeasure {
                bbox: [40, 50, 140, 80],
                matched: false,
                ic: String::new(),
                class_id: 0,
                sam_outline: None,
                sam_mask: None,
            },
            BoxMeasure {
                bbox: [40, 50, 140, 80],
                matched: true,
                ic: "NOT-IN-CATALOGUE".to_string(),
                class_id: 0,
                sam_outline: None,
                sam_mask: None,
            },
        ];
        let results = measure_boxes(Some(&document), &rgb, width, height, &boxes);
        assert!(results[0].is_none());
        let matched = results[1].as_ref().expect("matched box");
        assert_eq!(matched.status, MetrologyStatus::Pass);
        assert!(!matched.spans.is_empty());
    }

    #[test]
    fn measure_report_names_a_missing_scale_and_stays_quiet_when_off() {
        let width = 220_u32;
        let height = 140_u32;
        let rgb = white_on_black(width, height, 40, 50, 100, 30);
        let boxes = vec![BoxMeasure {
            bbox: [40, 50, 140, 80],
            matched: true,
            ic: "FAST-00124".to_string(),
            class_id: 0,
            sam_outline: None,
            sam_mask: None,
        }];
        let enabled = json!({ "metrology": { "enabled": true }, "camera": { "index": 0 } });
        let (results, lines) = measure_report(Some(&enabled), &rgb, width, height, &boxes);
        assert!(results[0].is_none());
        assert_eq!(lines, vec!["metrology skipped: no camera scale".to_string()]);

        let off = json!({ "metrology": { "enabled": false } });
        let (results, lines) = measure_report(Some(&off), &rgb, width, height, &boxes);
        assert!(results[0].is_none());
        assert!(lines.is_empty());
    }

    fn fill(data: &mut [u8], width: u32, height: u32, x: u32, y: u32, w: u32, h: u32, on: bool) {
        let value = if on { 255 } else { 0 };
        for row in y..(y + h).min(height) {
            for col in x..(x + w).min(width) {
                let index = ((row * width + col) * 3) as usize;
                data[index] = value;
                data[index + 1] = value;
                data[index + 2] = value;
            }
        }
    }

    fn span_length(span: &MetrologySpan) -> f64 {
        let dx = span.x2 - span.x1;
        let dy = span.y2 - span.y1;
        (dx * dx + dy * dy).sqrt()
    }

    #[test]
    fn a_bolt_uses_length_under_the_head() {
        let width = 260_u32;
        let height = 180_u32;
        let mut rgb = vec![0_u8; (width * height * 3) as usize];
        fill(&mut rgb, width, height, 40, 50, 30, 80, true);
        fill(&mut rgb, width, height, 70, 70, 120, 40, true);
        let mut settings = sample_settings(ThresholdMode::Otsu);
        settings.length_tolerance_mm = 0.8;
        settings.diameter_tolerance_mm = 0.8;
        let result = measure_method(
            &rgb,
            width,
            height,
            [40, 50, 190, 130],
            &settings,
            0.1,
            "hex bolt",
            &json!({ "lengthUnderHead": 12, "threadDiameter": 4, "thickness": 8 }),
            "bolt",
        )
        .expect("bolt");
        assert_eq!(result.status, MetrologyStatus::Pass, "{}", result.note);
        assert!(
            (result.length_mm - 12.0).abs() < 0.8,
            "under head {}",
            result.length_mm
        );
        assert!(
            (result.length_mm - 15.0).abs() > 1.5,
            "full length {}",
            result.length_mm
        );
        assert!(
            (result.diameter_mm - 4.0).abs() < 0.8,
            "thread {}",
            result.diameter_mm
        );
        assert!(
            (result.diameter_mm - 8.0).abs() > 1.5,
            "head width {}",
            result.diameter_mm
        );
        let length = result
            .spans
            .iter()
            .find(|span| span.kind == "length_under_head")
            .expect("length under head");
        let thread = result
            .spans
            .iter()
            .find(|span| span.kind == "thread_diameter")
            .expect("thread");
        assert!(!length.text.contains('Ø'), "{}", length.text);
        assert!(thread.text.starts_with("Ø "), "{}", thread.text);
        let drawn = span_length(length);
        assert!(
            (100.0..135.0).contains(&drawn),
            "length line {drawn} px is the full bolt"
        );
    }

    #[test]
    fn a_washer_reports_od_id_and_ignores_thickness() {
        let width = 200_u32;
        let height = 80_u32;
        let mut rgb = vec![0_u8; (width * height * 3) as usize];
        fill(&mut rgb, width, height, 30, 30, 80, 16, true);
        fill(&mut rgb, width, height, 50, 34, 40, 8, false);
        let mut settings = sample_settings(ThresholdMode::Fixed);
        settings.length_tolerance_mm = 0.6;
        settings.diameter_tolerance_mm = 0.6;
        let result = measure_method(
            &rgb,
            width,
            height,
            [30, 30, 110, 46],
            &settings,
            0.1,
            "washer",
            &json!({ "outerDiameter": 8, "innerDiameter": 4, "thickness": 9 }),
            "washer",
        )
        .expect("washer");
        assert_eq!(result.status, MetrologyStatus::Pass, "{}", result.note);
        let outer = result
            .spans
            .iter()
            .find(|span| span.kind == "outer_diameter")
            .expect("OD");
        let inner = result
            .spans
            .iter()
            .find(|span| span.kind == "inner_diameter")
            .expect("ID");
        let thickness = result
            .spans
            .iter()
            .find(|span| span.kind == "thickness")
            .expect("thickness");
        assert!(outer.text.starts_with("Ø "), "{}", outer.text);
        assert!(inner.text.starts_with("Ø "), "{}", inner.text);
        assert!(!thickness.text.contains('Ø'), "{}", thickness.text);
        assert!(
            thickness.text.starts_with("1.") || thickness.text.starts_with("2."),
            "{}",
            thickness.text
        );
        let missed = measure_method(
            &rgb,
            width,
            height,
            [30, 30, 110, 46],
            &settings,
            0.1,
            "washer",
            &json!({ "outerDiameter": 14, "innerDiameter": 4, "thickness": 1.6 }),
            "washer",
        )
        .expect("od miss");
        assert_eq!(missed.status, MetrologyStatus::DimensionMismatch);
        assert!(missed.note.contains("OD"), "{}", missed.note);
    }

    #[test]
    fn a_part_without_a_method_keeps_the_generic_caliper() {
        let width = 220_u32;
        let height = 140_u32;
        let rgb = white_on_black(width, height, 40, 50, 100, 30);
        let result = measure_method(
            &rgb,
            width,
            height,
            [40, 50, 140, 80],
            &sample_settings(ThresholdMode::Otsu),
            0.1,
            "",
            &json!({ "diameterMm": 3, "lengthMm": 10 }),
            "custom",
        )
        .expect("generic");
        assert_eq!(result.status, MetrologyStatus::Pass, "{}", result.note);
        assert!(
            (result.length_mm - 10.0).abs() < 0.5,
            "{}",
            result.length_mm
        );
        assert!(
            (result.diameter_mm - 3.0).abs() < 0.5,
            "{}",
            result.diameter_mm
        );
        assert!(result.spans.iter().any(|span| span.kind == "length"
            && !span.text.contains('Ø')
            && span.text.ends_with(" mm")));
        assert!(
            result
                .spans
                .iter()
                .any(|span| span.kind == "diameter" && span.text.starts_with("Ø "))
        );
    }

    #[test]
    fn a_label_class_is_not_measured() {
        let width = 220_u32;
        let height = 140_u32;
        let rgb = white_on_black(width, height, 40, 50, 100, 30);
        let document = json!({
            "metrology": {
                "enabled": true,
                "marginPercent": 5,
                "thresholdMode": "otsu",
                "minContourAreaPx": 200,
                "lengthToleranceMm": 0.5,
                "diameterToleranceMm": 0.5
            },
            "camera": {
                "index": 0,
                "scale": { "mmPerPx": 0.1, "width": width, "height": height }
            }
        });
        let label = vec![BoxMeasure {
            bbox: [40, 50, 140, 80],
            matched: true,
            ic: "LABEL".to_string(),
            class_id: 3,
            sam_outline: None,
            sam_mask: None,
        }];
        let skipped = measure_boxes(Some(&document), &rgb, width, height, &label);
        assert!(skipped[0].is_none());
        let part = vec![BoxMeasure {
            bbox: [40, 50, 140, 80],
            matched: true,
            ic: "NOT-IN-CATALOGUE".to_string(),
            class_id: 0,
            sam_outline: None,
            sam_mask: None,
        }];
        let measured = measure_boxes(Some(&document), &rgb, width, height, &part);
        assert!(measured[0].is_some());
    }

    #[test]
    fn a_nut_reports_across_flats_without_a_diameter_symbol() {
        let width = 160_u32;
        let height = 140_u32;
        let rgb = white_on_black(width, height, 20, 20, 50, 80);
        let mut settings = sample_settings(ThresholdMode::Otsu);
        settings.length_tolerance_mm = 0.5;
        let result = measure_method(
            &rgb,
            width,
            height,
            [20, 20, 70, 100],
            &settings,
            0.1,
            "nut",
            &json!({ "acrossFlats": 5, "thickness": 20 }),
            "nut",
        )
        .expect("nut");
        assert_eq!(result.status, MetrologyStatus::Pass, "{}", result.note);
        assert!((result.length_mm - 5.0).abs() < 0.5, "{}", result.length_mm);
        assert!(
            (result.length_mm - 8.0).abs() > 1.0,
            "thickness {}",
            result.length_mm
        );
        assert_eq!(result.spans.len(), 1);
        assert_eq!(result.spans[0].kind, "across_flats");
        assert!(
            !result.spans[0].text.contains('Ø'),
            "{}",
            result.spans[0].text
        );
    }

    #[test]
    fn a_cable_tie_measures_length_and_strap_width() {
        let width = 180_u32;
        let height = 80_u32;
        let rgb = white_on_black(width, height, 20, 30, 100, 16);
        let mut settings = sample_settings(ThresholdMode::Otsu);
        settings.length_tolerance_mm = 0.5;
        settings.diameter_tolerance_mm = 0.05;
        let result = measure_method(
            &rgb,
            width,
            height,
            [20, 30, 120, 46],
            &settings,
            0.1,
            "cable tie",
            &json!({ "length": 10, "strapWidth": 1.2 }),
            "cable_tie",
        )
        .expect("cable tie");
        assert_eq!(result.status, MetrologyStatus::Pass, "{}", result.note);
        assert_eq!(result.spans.len(), 2);
        assert!(
            result.spans.iter().all(|span| !span.text.contains('Ø')),
            "{:?}",
            result.spans
        );
        assert!(result.spans.iter().any(|span| span.kind == "length"));
        assert!(result.spans.iter().any(|span| span.kind == "width"));
    }

    #[test]
    fn a_spring_marks_only_the_coil_as_a_diameter() {
        let width = 180_u32;
        let height = 80_u32;
        let rgb = white_on_black(width, height, 20, 20, 80, 30);
        let mut settings = sample_settings(ThresholdMode::Otsu);
        settings.length_tolerance_mm = 0.5;
        settings.diameter_tolerance_mm = 0.5;
        let result = measure_method(
            &rgb,
            width,
            height,
            [20, 20, 100, 50],
            &settings,
            0.1,
            "spring",
            &json!({ "freeHeight": 3, "outerDiameter": 8 }),
            "spring",
        )
        .expect("spring");
        assert_eq!(result.status, MetrologyStatus::Pass, "{}", result.note);
        let height_span = result
            .spans
            .iter()
            .find(|span| span.kind == "free_height")
            .expect("height");
        let coil = result
            .spans
            .iter()
            .find(|span| span.kind == "coil_diameter")
            .expect("coil");
        assert!(!height_span.text.contains('Ø'), "{}", height_span.text);
        assert!(coil.text.starts_with("Ø "), "{}", coil.text);
        assert!(span_length(coil) > span_length(height_span));
    }

    #[test]
    fn a_saved_part_tolerance_overrides_the_global_band() {
        let gauges = vec![Gauge {
            kind: "across_flats",
            px: 130.0,
            expected: Some(10.0),
            diameter: false,
            ignored: false,
            line: [0.0, 0.0, 130.0, 0.0],
        }];
        let mut settings = sample_settings(ThresholdMode::Otsu);
        settings.length_tolerance_mm = 5.0;
        let pairs = vec![("acrossflats".to_string(), 10.0)];
        let open = result_from_gauges(
            &gauges,
            0.0,
            0.0,
            0.1,
            "nut",
            &settings,
            &pairs,
            &std::collections::HashMap::new(),
        )
        .expect("open band");
        assert_eq!(open.status, MetrologyStatus::Pass, "{}", open.note);
        let mut tolerances = std::collections::HashMap::new();
        tolerances.insert("acrossflats".to_string(), 0.5);
        let tight = result_from_gauges(
            &gauges,
            0.0,
            0.0,
            0.1,
            "nut",
            &settings,
            &pairs,
            &tolerances,
        )
        .expect("tight band");
        assert_eq!(tight.status, MetrologyStatus::DimensionMismatch);
        let (length, diameter) = generic_tolerance_overrides(
            &json!({ "h": 6.5, "OD": 13 }),
            &tolerances_from(&[("heightmm", 0.2), ("odmm", 0.4)]),
        );
        assert_eq!(length, Some(0.2));
        assert_eq!(diameter, Some(0.4));
    }

    fn tolerances_from(pairs: &[(&str, f64)]) -> std::collections::HashMap<String, f64> {
        pairs
            .iter()
            .map(|(key, value)| ((*key).to_string(), *value))
            .collect()
    }

    #[test]
    fn parse_settings_reads_and_clamps_sam_options() {
        let defaults = settings_from(Some(&json!({ "enabled": true })));
        assert!(defaults.use_sam);
        assert_eq!(defaults.sam_mask_threshold, 0.0);
        assert_eq!(defaults.sam_contour_epsilon, 0.004);

        let custom = settings_from(Some(&json!({
            "metrology": {
                "enabled": true,
                "useSam": false,
                "samMaskThreshold": 25.0,
                "samContourEpsilon": -0.5
            }
        })));
        assert!(!custom.use_sam);
        assert_eq!(custom.sam_mask_threshold, 10.0);
        assert_eq!(custom.sam_contour_epsilon, 0.0);
    }

    #[test]
    fn sam_contour_measures_tighter_than_cluttered_yolo_box_and_keeps_per_ic_tolerances() {
        let width = 240_u32;
        let height = 160_u32;
        // True part is 100x30 at (70..170, 65..95); YOLO box (40..200, 40..120) also contains
        // touching bright clutter on the left so Otsu on the whole crop inflates the measured box.
        let mut rgb = white_on_black(width, height, 70, 65, 100, 30);
        for row in 65..95 {
            for col in 42..72 {
                let idx = ((row * width + col) * 3) as usize;
                rgb[idx] = 255;
                rgb[idx + 1] = 255;
                rgb[idx + 2] = 255;
            }
        }
        let sam_poly = vec![
            [70.0, 65.0],
            [170.0, 65.0],
            [170.0, 95.0],
            [70.0, 95.0],
        ];
        let mut doc = json!({
            "metrology": {
                "enabled": true,
                "useSam": true,
                "marginPercent": 5,
                "thresholdMode": "otsu",
                "minContourAreaPx": 200,
                "lengthToleranceMm": 10.0,
                "diameterToleranceMm": 10.0
            },
            "camera": {
                "index": 0,
                "scale": { "mmPerPx": 0.1, "width": width, "height": height }
            }
        });
        let item_sam = BoxMeasure {
            bbox: [40, 40, 200, 120],
            matched: true,
            ic: "NOT-IN-CATALOGUE".to_string(),
            class_id: 0,
            sam_outline: Some(sam_poly),
            sam_mask: None,
        };
        let sam_measured = measure_boxes(Some(&doc), &rgb, width, height, &[item_sam.clone()])[0]
            .clone()
            .expect("sam measured");
        assert!((sam_measured.length_mm - 10.0).abs() < 0.3, "{sam_measured:?}");
        assert!((sam_measured.diameter_mm - 3.0).abs() < 0.3, "{sam_measured:?}");

        // With useSam = false, it falls back to the cluttered YOLO box crop.
        doc["metrology"]["useSam"] = json!(false);
        let fallback = measure_boxes(Some(&doc), &rgb, width, height, &[item_sam])[0]
            .clone()
            .expect("yolo fallback");
        assert!(fallback.length_mm > 12.0, "expected cluttered fallback > 12mm, got {:?}", fallback);

        // Per-IC tolerance override stays in force on the SAM contour path even when global tolerance is 10mm.
        let expected = ExpectedSize {
            length_mm: Some(12.0),
            diameter_mm: Some(3.0),
            description: "M3x12".to_string(),
        };
        let mut settings = settings_from(Some(&doc));
        settings.use_sam = true;
        settings.length_tolerance_mm = 0.5; // simulating per-IC override tighter than global 10mm
        let hit = caliper_from_outline(&[[70.0, 65.0], [170.0, 65.0], [170.0, 95.0], [70.0, 95.0]], 0.0, 0.0, &settings)
            .expect("sam hit");
        let judged = generic_from_hit(hit, 0.0, 0.0, 0.1, &expected, &settings).expect("judged");
        assert_eq!(judged.status, MetrologyStatus::DimensionMismatch);
    }

    #[test]
    fn sam_bolt_and_washer_measure_from_sam_mask_with_per_ic_tolerances() {
        // Washer outer 80x80 (8.0 mm OD) with inner hole 40x40 (4.0 mm ID) inside SamMaskCrop.
        let crop_w = 84_i32;
        let crop_h = 84_i32;
        let mut mask = vec![0u8; (crop_w * crop_h) as usize];
        for r in 2..82 {
            for c in 2..82 {
                let dx = c - 42;
                let dy = r - 42;
                let d2 = dx * dx + dy * dy;
                if d2 <= 40 * 40 && d2 >= 20 * 20 {
                    mask[(r * crop_w + c) as usize] = 1;
                }
            }
        }
        let sam_crop = crate::sam::SamMaskCrop {
            origin_x: 100,
            origin_y: 100,
            width: crop_w,
            height: crop_h,
            mask,
        };
        let outline = vec![
            [102.0, 142.0],
            [142.0, 102.0],
            [182.0, 142.0],
            [142.0, 182.0],
        ];
        let mut settings = sample_settings(ThresholdMode::Otsu);
        settings.length_tolerance_mm = 5.0;
        settings.diameter_tolerance_mm = 5.0;
        let dims = json!({ "odMm": 12.0, "idMm": 4.0 });
        let tol = tolerances_from(&[("odmm", 0.5)]);
        let res = measure_method_from_sam(
            Some(&outline),
            Some(&sam_crop),
            400,
            400,
            &settings,
            0.1,
            &dims,
            "washer",
            "washer",
            &tol,
        )
        .expect("washer sam result");
        // Global diameter tolerance is 5.0mm, but per-IC odmm=0.5mm rejects 8.0mm vs expected 12.0mm.
        assert_eq!(res.status, MetrologyStatus::DimensionMismatch, "{res:?}");
        assert!(res.spans.iter().any(|s| s.kind == "outer_diameter"));
        assert!(res.spans.iter().any(|s| s.kind == "inner_diameter"));
    }

    #[test]
    fn sam_contour_below_min_area_falls_back_to_yolo_box() {
        let width = 220_u32;
        let height = 140_u32;
        let rgb = white_on_black(width, height, 40, 50, 100, 30);
        let doc = json!({
            "metrology": {
                "enabled": true,
                "useSam": true,
                "minContourAreaPx": 200
            },
            "camera": {
                "index": 0,
                "scale": { "mmPerPx": 0.1, "width": width, "height": height }
            }
        });
        let tiny_sam = BoxMeasure {
            bbox: [40, 50, 140, 80],
            matched: true,
            ic: "NOT-IN-CATALOGUE".to_string(),
            class_id: 0,
            sam_outline: Some(vec![[40.0, 50.0], [45.0, 50.0], [45.0, 55.0], [40.0, 55.0]]),
            sam_mask: None,
        };
        let res = measure_boxes(Some(&doc), &rgb, width, height, &[tiny_sam])[0]
            .clone()
            .expect("fallback from tiny sam contour");
        assert!((res.length_mm - 10.0).abs() < 0.3, "{res:?}");
    }

    fn assert_spans_inside_outline(result: &MetrologyResult, outline: &[[f64; 2]]) {
        assert!(!result.spans.is_empty(), "expected spans on {result:?}");
        let mut contour: Vector<Point2f> = Vector::with_capacity(outline.len());
        for &[x, y] in outline {
            contour.push(Point2f::new(x as f32, y as f32));
        }
        for span in &result.spans {
            let mid_x = (span.x1 + span.x2) * 0.5;
            let mid_y = (span.y1 + span.y2) * 0.5;
            for (label, px, py) in [
                ("start", span.x1, span.y1),
                ("mid", mid_x, mid_y),
                ("end", span.x2, span.y2),
            ] {
                let dist = opencv::imgproc::point_polygon_test(
                    &contour,
                    Point2f::new(px as f32, py as f32),
                    true,
                )
                .expect("point_polygon_test");
                assert!(
                    dist >= -1.5,
                    "span {} {label} ({px:.1}, {py:.1}) fell outside SAM contour (dist={dist:.2})",
                    span.kind
                );
            }
        }
    }

    #[test]
    fn sam_l_shaped_hinge_plate_calipers_stay_inside_contour() {
        let l_outline = vec![
            [100.0, 100.0],
            [260.0, 100.0],
            [260.0, 140.0],
            [140.0, 140.0],
            [140.0, 260.0],
            [100.0, 260.0],
        ];
        let doc = json!({
            "metrology": {
                "enabled": true,
                "useSam": true,
                "minContourAreaPx": 200
            },
            "camera": {
                "index": 0,
                "scale": { "mmPerPx": 0.1, "width": 400, "height": 400 }
            }
        });
        let item = BoxMeasure {
            bbox: [90, 90, 270, 270],
            matched: true,
            ic: "HINGE-L".to_string(),
            class_id: 0,
            sam_outline: Some(l_outline.clone()),
            sam_mask: None,
        };
        let res = measure_boxes(Some(&doc), &[0u8; 400 * 400 * 3], 400, 400, &[item])[0]
            .clone()
            .expect("hinge plate SAM result");
        assert_spans_inside_outline(&res, &l_outline);
    }

    #[test]
    fn sam_bolt_calipers_stay_inside_contour_for_bolt_and_generic() {
        // Horizontal bolt: head x=60..90 (y=75..125, h=50), shank x=90..240 (y=90..110, h=20).
        let bolt_outline = vec![
            [60.0, 75.0],
            [90.0, 75.0],
            [90.0, 90.0],
            [240.0, 90.0],
            [240.0, 110.0],
            [90.0, 110.0],
            [90.0, 125.0],
            [60.0, 125.0],
        ];
        let settings = sample_settings(ThresholdMode::Otsu);
        // Method = "bolt"
        let bolt_dims = json!({ "lengthUnderHeadMm": 15.0, "threadMm": 2.0 });
        let bolt_res = measure_method_from_sam(
            Some(&bolt_outline),
            None,
            320,
            200,
            &settings,
            0.1,
            &bolt_dims,
            "bolt",
            "bolt",
            &HashMap::new(),
        )
        .expect("bolt method SAM result");
        assert_spans_inside_outline(&bolt_res, &bolt_outline);

        // Generic fallback (e.g. bolt with no method / custom)
        let doc = json!({
            "metrology": {
                "enabled": true,
                "useSam": true,
                "minContourAreaPx": 200
            },
            "camera": {
                "index": 0,
                "scale": { "mmPerPx": 0.1, "width": 320, "height": 200 }
            }
        });
        let item = BoxMeasure {
            bbox: [55, 70, 245, 130],
            matched: true,
            ic: "BOLT-GENERIC".to_string(),
            class_id: 0,
            sam_outline: Some(bolt_outline.clone()),
            sam_mask: None,
        };
        let generic_res = measure_boxes(Some(&doc), &[0u8; 320 * 200 * 3], 320, 200, &[item])[0]
            .clone()
            .expect("bolt generic SAM result");
        assert_spans_inside_outline(&generic_res, &bolt_outline);
    }

    #[test]
    fn sam_method_for_uses_catalogue_rules_and_kind() {
        let bolt_rule = crate::part_size::measurement_rules(&json!({
            "diameter_rule": "thread",
            "length_rule": "length_mm"
        }));
        assert_eq!(sam_method_for("", "", &bolt_rule), "bolt");
        assert_eq!(sam_method_for("custom", "", &bolt_rule), "bolt");

        let empty_rules = crate::part_size::measurement_rules(&json!({}));
        assert_eq!(sam_method_for("", "bolt", &empty_rules), "bolt");
        assert_eq!(sam_method_for("", "Hex Bolt", &empty_rules), "bolt");
        assert_eq!(sam_method_for("", "nut", &empty_rules), "nut");

        let nut_rule = crate::part_size::measurement_rules(&json!({
            "diameter_rule": "af_mm",
            "length_rule": "height_mm"
        }));
        assert_eq!(sam_method_for("", "", &nut_rule), "nut");

        let washer_rule = crate::part_size::measurement_rules(&json!({
            "diameter_rule": "od_mm",
            "length_rule": "thickness_mm"
        }));
        assert_eq!(sam_method_for("", "", &washer_rule), "washer");
        assert_eq!(sam_method_for("", "hinge_plate", &empty_rules), "");
    }

    #[test]
    fn sam_m8x25_bolt_reports_shank_diameter_and_under_head_length() {
        // 0.1 mm/px -> M8x25 hex bolt: 13 mm head (130 px wide, 50 px long) + 8 mm shank (80 px wide, 250 px long).
        let settings = sample_settings(ThresholdMode::Otsu);
        let bolt_25 = vec![
            [20.0, 20.0],
            [70.0, 20.0],
            [70.0, 45.0],
            [320.0, 45.0],
            [320.0, 125.0],
            [70.0, 125.0],
            [70.0, 150.0],
            [20.0, 150.0],
        ];
        let dims_25 = json!({
            "diameter_rule": "thread",
            "length_rule": "length_mm",
            "threadMm": 8.0,
            "lengthMm": 25.0
        });
        let rules_25 = crate::part_size::measurement_rules(&dims_25);
        let resolved_method = sam_method_for("", "bolt", &rules_25);
        assert_eq!(resolved_method, "bolt");

        let res_25 = measure_method_from_sam(
            Some(&bolt_25),
            None,
            400,
            200,
            &settings,
            0.1,
            &dims_25,
            resolved_method,
            "bolt",
            &HashMap::new(),
        )
        .expect("M8x25 SAM result");
        assert_eq!(res_25.status, MetrologyStatus::Pass);
        assert!(
            (res_25.diameter_mm - 8.0).abs() < 0.8,
            "expected shank diameter ~8 mm (not 13 mm head), got {}",
            res_25.diameter_mm
        );
        assert!(
            (res_25.length_mm - 25.0).abs() < 1.2,
            "expected under-head length ~25 mm (not 30 mm overall), got {}",
            res_25.length_mm
        );
        assert_spans_inside_outline(&res_25, &bolt_25);

        // Long bolt M8x50: head 5 mm (50 px) + shank 50 mm (500 px) -> head is ~9% of total length.
        let bolt_50 = vec![
            [20.0, 20.0],
            [70.0, 20.0],
            [70.0, 45.0],
            [570.0, 45.0],
            [570.0, 125.0],
            [70.0, 125.0],
            [70.0, 150.0],
            [20.0, 150.0],
        ];
        let dims_50 = json!({
            "diameter_rule": "thread",
            "length_rule": "length_mm",
            "threadMm": 8.0,
            "lengthMm": 50.0
        });
        let res_50 = measure_method_from_sam(
            Some(&bolt_50),
            None,
            640,
            200,
            &settings,
            0.1,
            &dims_50,
            "bolt",
            "bolt",
            &HashMap::new(),
        )
        .expect("M8x50 SAM result");
        assert_eq!(res_50.status, MetrologyStatus::Pass);
        assert!(
            (res_50.diameter_mm - 8.0).abs() < 0.8,
            "expected M8x50 shank diameter ~8 mm, got {}",
            res_50.diameter_mm
        );
        assert!(
            (res_50.length_mm - 50.0).abs() < 1.5,
            "expected M8x50 under-head length ~50 mm, got {}",
            res_50.length_mm
        );

        // Per-IC tolerance override on threadmm fails when actual shank (8 mm) differs from expected (10 mm).
        let wrong_dims = json!({
            "diameter_rule": "thread",
            "length_rule": "length_mm",
            "threadMm": 10.0,
            "lengthMm": 25.0
        });
        let mut tolerances = HashMap::new();
        tolerances.insert("threadmm".to_string(), 0.5);
        let fail_res = measure_method_from_sam(
            Some(&bolt_25),
            None,
            400,
            200,
            &settings,
            0.1,
            &wrong_dims,
            "bolt",
            "bolt",
            &tolerances,
        )
        .expect("M8 vs M10 SAM result");
        assert_eq!(fail_res.status, MetrologyStatus::DimensionMismatch);
    }

    #[test]
    fn sam_headless_bolt_reports_shank_diameter_and_overall_length() {
        let settings = sample_settings(ThresholdMode::Otsu);
        let stud_outline = vec![
            [30.0, 60.0],
            [280.0, 60.0],
            [280.0, 140.0],
            [30.0, 140.0],
        ];
        let dims = json!({
            "diameter_rule": "thread",
            "length_rule": "length_mm",
            "threadMm": 8.0,
            "lengthMm": 25.0
        });
        let res = measure_method_from_sam(
            Some(&stud_outline),
            None,
            340,
            200,
            &settings,
            0.1,
            &dims,
            "bolt",
            "bolt",
            &HashMap::new(),
        )
        .expect("headless bolt SAM result");
        assert_eq!(res.status, MetrologyStatus::Pass);
        assert!((res.diameter_mm - 8.0).abs() < 0.8);
        assert!((res.length_mm - 25.0).abs() < 1.0);
        assert_spans_inside_outline(&res, &stud_outline);
    }

    #[test]
    fn sam_nut_with_af_rule_measures_across_flats() {
        let settings = sample_settings(ThresholdMode::Otsu);
        // 0.1 mm/px -> 13 mm x 13 mm across-flats nut proxy outline (130 x 130 px).
        let nut_outline = vec![
            [50.0, 35.0],
            [180.0, 35.0],
            [180.0, 165.0],
            [50.0, 165.0],
        ];
        let dims = json!({
            "diameter_rule": "af_mm",
            "afMm": 13.0
        });
        let rules = crate::part_size::measurement_rules(&dims);
        let method = sam_method_for("", "", &rules);
        assert_eq!(method, "nut");

        let mut tolerances = HashMap::new();
        tolerances.insert("afmm".to_string(), 0.4);
        let res = measure_method_from_sam(
            Some(&nut_outline),
            None,
            240,
            200,
            &settings,
            0.1,
            &dims,
            method,
            "nut",
            &tolerances,
        )
        .expect("nut SAM result");
        assert_eq!(res.status, MetrologyStatus::Pass);
        assert!((res.length_mm - 13.0).abs() < 0.4);
        let af_span = res
            .spans
            .iter()
            .find(|span| span.kind == "across_flats")
            .expect("across_flats span");
        assert!(af_span.text.contains("13.0"));
        assert!(!af_span.text.contains('Ø'));
    }

    #[test]
    fn mm_per_px_adjusts_for_active_crop_roi_and_calibrated_crop_w() {
        // Scale calibrated on a 1920px full frame (cropW absent => 1.0): 0.1 mm/px.
        // With a 50% width cropRoi, the cropped full-res frame is 960px wide -> still 0.1 mm/px!
        let doc_uncropped_scale = json!({
            "cropRoi": { "x": 0.25, "y": 0.25, "w": 0.5, "h": 0.5 },
            "camera": {
                "index": 0,
                "byIndex": {
                    "0": {
                        "scale": { "mmPerPx": 0.1, "width": 1920, "height": 1080 }
                    }
                }
            }
        });
        let cropped_mm = mm_per_px(&doc_uncropped_scale, 960).unwrap();
        assert!((cropped_mm - 0.1).abs() < 1e-9, "{cropped_mm}");

        // Scale calibrated while a 50% width cropRoi was active (width=960, cropW=0.5, mmPerPx=0.1).
        // When cropRoi is cleared, full-res frame is 1920px wide -> still 0.1 mm/px!
        let doc_cropped_scale = json!({
            "cropRoi": null,
            "camera": {
                "index": 0,
                "byIndex": {
                    "0": {
                        "scale": { "mmPerPx": 0.1, "width": 960, "height": 540, "cropW": 0.5 }
                    }
                }
            }
        });
        let full_mm = mm_per_px(&doc_cropped_scale, 1920).unwrap();
        assert!((full_mm - 0.1).abs() < 1e-9, "{full_mm}");
    }
}
