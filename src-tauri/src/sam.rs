//! Optional SAM 2.1 Base+ ONNX encoder and decoder sessions.
//!
//! Startup checks the same models directories used by YOLO and DINOv2 for
//! `sam2.1_hiera_base_plus.encoder.onnx` and `sam2.1_hiera_base_plus.decoder.onnx`.
//! Both files must exist to load the pair. When either is missing, both sessions
//! stay unloaded and YOLO/DINOv2 detection continues unchanged.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use opencv::core::{Mat, Point, Vector};
use serde::Serialize;

use crate::detect;
use crate::inference_ep::{self, Provider};

pub(crate) const ENCODER_FILE: &str = "sam2.1_hiera_base_plus.encoder.onnx";
pub(crate) const DECODER_FILE: &str = "sam2.1_hiera_base_plus.decoder.onnx";
const SAM_IMAGE_SIZE: usize = 1024;
const SAM_MASK_INPUT_SIZE: usize = 256;
const DEFAULT_MASK_THRESHOLD: f32 = 0.0;
const DEFAULT_CONTOUR_EPSILON: f64 = 0.004;
const IMAGENET_MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const IMAGENET_STD: [f32; 3] = [0.229, 0.224, 0.225];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SamOptions {
    pub mask_threshold: f32,
    pub contour_epsilon: f64,
}

impl Default for SamOptions {
    fn default() -> Self {
        Self {
            mask_threshold: DEFAULT_MASK_THRESHOLD,
            contour_epsilon: DEFAULT_CONTOUR_EPSILON,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SamMaskCrop {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: i32,
    pub height: i32,
    /// Row-major `width * height` foreground mask (`1` = foreground, `0` = background).
    pub mask: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SamSegment {
    pub outline: Vec<[f64; 2]>,
    pub mask_crop: Option<SamMaskCrop>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SamPort {
    pub name: String,
    pub shape: Vec<i64>,
    pub dtype: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamSessionStatus {
    pub loaded: bool,
    pub path: String,
    pub inputs: Vec<SamPort>,
    pub outputs: Vec<SamPort>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamStatus {
    pub loaded: bool,
    pub encoder: SamSessionStatus,
    pub decoder: SamSessionStatus,
    pub message: String,
}

struct State {
    encoder: Option<ort::session::Session>,
    decoder: Option<ort::session::Session>,
    status: SamStatus,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

fn candidate_dirs(
    exe: Option<&Path>,
    app_models: Option<&Path>,
    manifest_dir: &Path,
) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = exe.and_then(|path| path.parent()) {
        dirs.push(dir.join("models"));
    }
    if let Some(dir) = app_models {
        let candidate = dir.to_path_buf();
        if !dirs.contains(&candidate) {
            dirs.push(candidate);
        }
    }
    let dev_models = manifest_dir.join("models");
    if !dirs.contains(&dev_models) {
        dirs.push(dev_models);
    }
    dirs
}

/// Resolve encoder and decoder paths using the same model directories as YOLO and DINOv2:
/// `<exe_dir>/models/`, `<app_data_dir>/models/`, then `src-tauri/models/`.
/// A directory containing both files wins; otherwise each file resolves independently.
pub(crate) fn resolve_model_paths(
    exe: Option<&Path>,
    app_models: Option<&Path>,
    manifest_dir: &Path,
) -> (PathBuf, PathBuf) {
    let dirs = candidate_dirs(exe, app_models, manifest_dir);
    for dir in &dirs {
        let enc = dir.join(ENCODER_FILE);
        let dec = dir.join(DECODER_FILE);
        if enc.is_file() && dec.is_file() {
            return (enc, dec);
        }
    }
    let pick = |file_name: &str| {
        dirs.iter()
            .map(|dir| dir.join(file_name))
            .find(|path| path.is_file())
            .unwrap_or_else(|| manifest_dir.join("models").join(file_name))
    };
    (pick(ENCODER_FILE), pick(DECODER_FILE))
}

fn model_paths() -> (PathBuf, PathBuf) {
    let app_models = crate::local_config::app_data_dir()
        .ok()
        .map(|dir| dir.join("models"));
    resolve_model_paths(
        std::env::current_exe().ok().as_deref(),
        app_models.as_deref(),
        Path::new(env!("CARGO_MANIFEST_DIR")),
    )
}

/// Load both SAM 2.1 Base+ sessions on startup when both files exist.
/// Missing files leave the sessions unloaded and do not touch YOLO or DINOv2.
pub(crate) fn load_on_startup() {
    let (encoder_path, decoder_path) = model_paths();
    load_from_paths(&encoder_path, &decoder_path);
}

fn unloaded_session_status(path: &Path) -> SamSessionStatus {
    SamSessionStatus {
        loaded: false,
        path: path.display().to_string(),
        inputs: Vec::new(),
        outputs: Vec::new(),
    }
}

fn loaded_session_status(path: &Path, session: &ort::session::Session) -> SamSessionStatus {
    SamSessionStatus {
        loaded: true,
        path: path.display().to_string(),
        inputs: ports(session.inputs()),
        outputs: ports(session.outputs()),
    }
}

fn missing_message(
    encoder_exists: bool,
    decoder_exists: bool,
    encoder_path: &Path,
    decoder_path: &Path,
) -> String {
    match (encoder_exists, decoder_exists) {
        (false, false) => format!(
            "SAM models not found (expected {ENCODER_FILE} and {DECODER_FILE})."
        ),
        (false, true) => format!(
            "SAM models not found: encoder is missing at {}.",
            encoder_path.display()
        ),
        (true, false) => format!(
            "SAM models not found: decoder is missing at {}.",
            decoder_path.display()
        ),
        (true, true) => unreachable!(),
    }
}

pub(crate) fn load_from_paths(encoder_path: &Path, decoder_path: &Path) -> SamStatus {
    let encoder_exists = encoder_path.is_file();
    let decoder_exists = decoder_path.is_file();
    if !encoder_exists || !decoder_exists {
        let status = SamStatus {
            loaded: false,
            encoder: unloaded_session_status(encoder_path),
            decoder: unloaded_session_status(decoder_path),
            message: missing_message(encoder_exists, decoder_exists, encoder_path, decoder_path),
        };
        *lock(&STATE) = Some(State {
            encoder: None,
            decoder: None,
            status: status.clone(),
        });
        log_status(&status);
        return status;
    }

    let status = match open_pair(encoder_path, decoder_path) {
        Ok((encoder, decoder, notes)) => {
            let mut message = format!(
                "SAM 2.1 Base+ sessions are ready. Loaded encoder from {} and decoder from {}.",
                encoder_path.display(),
                decoder_path.display()
            );
            for note in notes {
                message.push(' ');
                message.push_str(&note);
            }
            let status = SamStatus {
                loaded: true,
                encoder: loaded_session_status(encoder_path, &encoder),
                decoder: loaded_session_status(decoder_path, &decoder),
                message,
            };
            *lock(&STATE) = Some(State {
                encoder: Some(encoder),
                decoder: Some(decoder),
                status: status.clone(),
            });
            status
        }
        Err(err) => {
            let status = SamStatus {
                loaded: false,
                encoder: unloaded_session_status(encoder_path),
                decoder: unloaded_session_status(decoder_path),
                message: format!(
                    "SAM models failed to load ({err}). YOLO and DINOv2 are unchanged."
                ),
            };
            *lock(&STATE) = Some(State {
                encoder: None,
                decoder: None,
                status: status.clone(),
            });
            status
        }
    };

    log_status(&status);
    status
}

fn open_pair(
    encoder_path: &Path,
    decoder_path: &Path,
) -> Result<(ort::session::Session, ort::session::Session, Vec<String>), String> {
    let mut notes = Vec::new();
    let (encoder, enc_note) = open_sam_session("encoder", encoder_path, true)?;
    if let Some(note) = enc_note {
        notes.push(note);
    }
    // The dynamic-shape SAM decoder causes a native crash in the OpenVINO GPU plugin,
    // so keep the decoder on standard ONNX Runtime.
    let (decoder, dec_note) = open_sam_session("decoder", decoder_path, false)?;
    if let Some(note) = dec_note {
        notes.push(note);
    }
    Ok((encoder, decoder, notes))
}

fn open_sam_session(
    role: &str,
    path: &Path,
    allow_openvino: bool,
) -> Result<(ort::session::Session, Option<String>), String> {
    let env = detect::runtime().map_err(|err| format!("SAM {role} failed to load ({err})"))?;
    let requested = inference_ep::selected_provider();
    if allow_openvino && inference_ep::wants_openvino() {
        match detect::open_openvino_session(&env, path) {
            Ok(session) => return Ok((session, None)),
            Err(err) => {
                // Keep YOLO and DINOv2 OpenVINO state untouched if SAM falls back.
                eprintln!(
                    "warning: SAM {role} OpenVINO session failed ({err}); falling back to ONNX Runtime."
                );
            }
        }
    }
    match detect::open_session(&env, path, requested) {
        Ok(session) => Ok((session, None)),
        Err(err) if requested != Provider::Cpu => match detect::open_session(&env, path, Provider::Cpu) {
            Ok(session) => Ok((
                session,
                Some(format!(
                    "{} did not start for SAM {role}. Using CPU.",
                    requested.label()
                )),
            )),
            Err(cpu_err) => Err(format!("SAM {role} failed to load ({err} {cpu_err})")),
        },
        Err(err) => Err(format!("SAM {role} failed to load ({err})")),
    }
}

fn ports(outlets: &[ort::value::Outlet]) -> Vec<SamPort> {
    outlets
        .iter()
        .map(|outlet| SamPort {
            name: outlet.name().to_string(),
            shape: outlet
                .dtype()
                .tensor_shape()
                .map(|shape| shape.to_vec())
                .unwrap_or_default(),
            dtype: outlet.dtype().to_string(),
        })
        .collect()
}

fn idle_status() -> SamStatus {
    let (encoder_path, decoder_path) = model_paths();
    SamStatus {
        loaded: false,
        encoder: unloaded_session_status(&encoder_path),
        decoder: unloaded_session_status(&decoder_path),
        message: "SAM sessions have not been loaded.".to_string(),
    }
}

/// Whether both SAM 2.1 Base+ sessions loaded, plus their input and output names and shapes.
#[tauri::command]
pub fn sam_status() -> SamStatus {
    let guard = lock(&STATE);
    let Some(state) = guard.as_ref() else {
        return idle_status();
    };
    let mut status = state.status.clone();
    if let Some(encoder) = state.encoder.as_ref() {
        status.encoder.inputs = ports(encoder.inputs());
        status.encoder.outputs = ports(encoder.outputs());
    }
    if let Some(decoder) = state.decoder.as_ref() {
        status.decoder.inputs = ports(decoder.inputs());
        status.decoder.outputs = ports(decoder.outputs());
    }
    status
}

fn log_status(status: &SamStatus) {
    eprintln!("{}", status.message);
    if !status.loaded {
        return;
    }
    for port in &status.encoder.inputs {
        eprintln!("SAM encoder input {} {}", port.name, port.dtype);
    }
    for port in &status.encoder.outputs {
        eprintln!("SAM encoder output {} {}", port.name, port.dtype);
    }
    for port in &status.decoder.inputs {
        eprintln!("SAM decoder input {} {}", port.name, port.dtype);
    }
    for port in &status.decoder.outputs {
        eprintln!("SAM decoder output {} {}", port.name, port.dtype);
    }
}

pub(crate) fn is_loaded() -> bool {
    lock(&STATE)
        .as_ref()
        .is_some_and(|state| state.encoder.is_some() && state.decoder.is_some())
}

fn preprocess_image(rgb: &[u8], width: u32, height: u32) -> Result<Vec<f32>, String> {
    if width == 0 || height == 0 || width > i32::MAX as u32 || height > i32::MAX as u32 {
        return Err("SAM frame is empty.".to_string());
    }
    let width = width as usize;
    let height = height as usize;
    let expected = width.saturating_mul(height).saturating_mul(3);
    if expected == 0 || rgb.len() < expected {
        return Err("SAM frame is incomplete.".to_string());
    }
    let resized = detect::resize_linear(&rgb[..expected], width, height, SAM_IMAGE_SIZE, SAM_IMAGE_SIZE);
    let plane = SAM_IMAGE_SIZE * SAM_IMAGE_SIZE;
    if resized.len() < plane * 3 {
        return Err("SAM resize failed.".to_string());
    }
    let mut data = vec![0.0f32; 3 * plane];
    for index in 0..plane {
        let src = index * 3;
        for channel in 0..3 {
            let unit = f32::from(resized[src + channel]) / 255.0;
            data[channel * plane + index] = (unit - IMAGENET_MEAN[channel]) / IMAGENET_STD[channel];
        }
    }
    Ok(data)
}

fn box_prompt_coords(bbox: [i32; 4], width: u32, height: u32) -> Option<[f32; 4]> {
    if width == 0 || height == 0 {
        return None;
    }
    let left = bbox[0].min(bbox[2]);
    let top = bbox[1].min(bbox[3]);
    let right = bbox[0].max(bbox[2]);
    let bottom = bbox[1].max(bbox[3]);
    if right <= left || bottom <= top {
        return None;
    }
    let sx = SAM_IMAGE_SIZE as f64 / f64::from(width);
    let sy = SAM_IMAGE_SIZE as f64 / f64::from(height);
    let max_coord = SAM_IMAGE_SIZE as f32;
    Some([
        ((f64::from(left) * sx) as f32).clamp(0.0, max_coord),
        ((f64::from(top) * sy) as f32).clamp(0.0, max_coord),
        ((f64::from(right) * sx) as f32).clamp(0.0, max_coord),
        ((f64::from(bottom) * sy) as f32).clamp(0.0, max_coord),
    ])
}

/// Bilinear upsample matching PyTorch `align_corners=False`, thresholded at logit > `threshold`.
fn upsample_and_threshold_mask(
    logits: &[f32],
    mask_w: usize,
    mask_h: usize,
    out_size: usize,
    threshold: f32,
) -> Vec<u8> {
    let mut out = vec![0u8; out_size * out_size];
    if mask_w == 0 || mask_h == 0 || out_size == 0 || logits.len() < mask_w * mask_h {
        return out;
    }
    let scale_x = mask_w as f32 / out_size as f32;
    let scale_y = mask_h as f32 / out_size as f32;

    let mut x0s = Vec::with_capacity(out_size);
    let mut x1s = Vec::with_capacity(out_size);
    let mut dxs = Vec::with_capacity(out_size);
    for ox in 0..out_size {
        let sx = ((ox as f32 + 0.5) * scale_x - 0.5).clamp(0.0, (mask_w - 1) as f32);
        let x0 = sx.floor() as usize;
        let x1 = (x0 + 1).min(mask_w - 1);
        x0s.push(x0);
        x1s.push(x1);
        dxs.push(sx - x0 as f32);
    }

    for oy in 0..out_size {
        let sy = ((oy as f32 + 0.5) * scale_y - 0.5).clamp(0.0, (mask_h - 1) as f32);
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(mask_h - 1);
        let dy = sy - y0 as f32;
        let row0 = &logits[y0 * mask_w..(y0 + 1) * mask_w];
        let row1 = &logits[y1 * mask_w..(y1 + 1) * mask_w];
        let dst_row = &mut out[oy * out_size..(oy + 1) * out_size];
        for ox in 0..out_size {
            let x0 = x0s[ox];
            let x1 = x1s[ox];
            let dx = dxs[ox];
            let top = row0[x0] + (row0[x1] - row0[x0]) * dx;
            let bot = row1[x0] + (row1[x1] - row1[x0]) * dx;
            let val = top + (bot - top) * dy;
            if val > threshold {
                dst_row[ox] = 255;
            }
        }
    }
    out
}

fn build_mask_crop(
    binary_bytes: &[u8],
    outline: &[[f64; 2]],
    frame_w: u32,
    frame_h: u32,
) -> Option<SamMaskCrop> {
    if outline.len() < 3
        || frame_w == 0
        || frame_h == 0
        || binary_bytes.len() < SAM_IMAGE_SIZE * SAM_IMAGE_SIZE
    {
        return None;
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &[x, y] in outline {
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
    let mut mask = vec![0u8; (width as usize).saturating_mul(height as usize)];
    let scale_x = SAM_IMAGE_SIZE as f64 / f64::from(frame_w);
    let scale_y = SAM_IMAGE_SIZE as f64 / f64::from(frame_h);
    let max_idx = (SAM_IMAGE_SIZE - 1) as isize;
    for row in 0..height {
        let sy = ((((f64::from(origin_y + row) + 0.5) * scale_y) - 0.5).round() as isize)
            .clamp(0, max_idx) as usize;
        let src_row = &binary_bytes[sy * SAM_IMAGE_SIZE..(sy + 1) * SAM_IMAGE_SIZE];
        let dst_row =
            &mut mask[(row as usize) * (width as usize)..(row as usize + 1) * (width as usize)];
        for col in 0..width {
            let sx = ((((f64::from(origin_x + col) + 0.5) * scale_x) - 0.5).round() as isize)
                .clamp(0, max_idx) as usize;
            if src_row[sx] > 0 {
                dst_row[col as usize] = 1;
            }
        }
    }
    Some(SamMaskCrop {
        origin_x,
        origin_y,
        width,
        height,
        mask,
    })
}

fn extract_segment_from_logits(
    logits: &[f32],
    mask_w: usize,
    mask_h: usize,
    frame_w: u32,
    frame_h: u32,
    options: SamOptions,
) -> Option<SamSegment> {
    if mask_w == 0 || mask_h == 0 || frame_w == 0 || frame_h == 0 || logits.len() < mask_w * mask_h {
        return None;
    }
    let threshold = if options.mask_threshold.is_finite() {
        options.mask_threshold
    } else {
        DEFAULT_MASK_THRESHOLD
    };
    let binary_bytes = upsample_and_threshold_mask(
        &logits[..mask_w * mask_h],
        mask_w,
        mask_h,
        SAM_IMAGE_SIZE,
        threshold,
    );
    let binary = Mat::new_rows_cols_with_bytes::<u8>(
        SAM_IMAGE_SIZE as i32,
        SAM_IMAGE_SIZE as i32,
        &binary_bytes,
    )
    .ok()?;
    let mut contours: Vector<Vector<Point>> = Vector::new();
    opencv::imgproc::find_contours(
        &binary,
        &mut contours,
        opencv::imgproc::RETR_EXTERNAL,
        opencv::imgproc::CHAIN_APPROX_SIMPLE,
        Point::new(0, 0),
    )
    .ok()?;

    let mut best: Option<Vector<Point>> = None;
    let mut best_area = 0.0_f64;
    for index in 0..contours.len() {
        let Ok(contour) = contours.get(index) else {
            continue;
        };
        let Ok(area) = opencv::imgproc::contour_area(&contour, false) else {
            continue;
        };
        let area = area.abs();
        if area < 4.0 {
            continue;
        }
        if area > best_area {
            best_area = area;
            best = Some(contour);
        }
    }
    let best = best?;
    let chosen = if options.contour_epsilon.is_finite() && options.contour_epsilon > 0.0 {
        let perimeter = opencv::imgproc::arc_length(&best, true).unwrap_or(0.0);
        let epsilon = (perimeter * options.contour_epsilon).max(0.25);
        let mut approx: Vector<Point> = Vector::new();
        if opencv::imgproc::approx_poly_dp(&best, &mut approx, epsilon, true).is_ok()
            && approx.len() >= 3
        {
            approx
        } else if best.len() >= 3 {
            best
        } else {
            return None;
        }
    } else if best.len() >= 3 {
        best
    } else {
        return None;
    };

    let fw = f64::from(frame_w);
    let fh = f64::from(frame_h);
    let denom = SAM_IMAGE_SIZE as f64;
    let round1 = |v: f64| (v * 10.0).round() / 10.0;
    let mut outline = Vec::with_capacity(chosen.len());
    for pt in chosen {
        let px = ((f64::from(pt.x) + 0.5) * fw / denom).clamp(0.0, fw);
        let py = ((f64::from(pt.y) + 0.5) * fh / denom).clamp(0.0, fh);
        outline.push([round1(px), round1(py)]);
    }
    if outline.len() < 3 {
        return None;
    }
    let mask_crop = build_mask_crop(&binary_bytes, &outline, frame_w, frame_h);
    Some(SamSegment { outline, mask_crop })
}

#[cfg(test)]
fn mask_logits_to_outline(
    logits: &[f32],
    mask_w: usize,
    mask_h: usize,
    frame_w: u32,
    frame_h: u32,
) -> Option<Vec<[f64; 2]>> {
    extract_segment_from_logits(
        logits,
        mask_w,
        mask_h,
        frame_w,
        frame_h,
        SamOptions::default(),
    )
    .map(|segment| segment.outline)
}

fn owned_f32_tensor(
    outputs: &ort::session::SessionOutputs<'_>,
    name: &str,
) -> Result<(Vec<usize>, Vec<f32>), String> {
    let value = outputs
        .get(name)
        .ok_or_else(|| format!("SAM encoder missing output '{name}'."))?;
    let (shape, data) = value
        .try_extract_tensor::<f32>()
        .map_err(|err| format!("SAM encoder output '{name}' failed: {err}"))?;
    let dims = shape
        .iter()
        .map(|dim| usize::try_from(*dim).map_err(|_| format!("invalid dim {dim} for '{name}'")))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((dims, data.to_vec()))
}

fn best_mask_index(iou_scores: &[f32], num_masks: usize) -> usize {
    let mut best_idx = 0;
    let mut best_iou = f32::NEG_INFINITY;
    for (idx, &score) in iou_scores.iter().take(num_masks).enumerate() {
        if score.is_finite() && score > best_iou {
            best_iou = score;
            best_idx = idx;
        }
    }
    best_idx
}

fn decode_box_segment(
    decoder: &mut ort::session::Session,
    image_embed: (&[usize], &[f32]),
    high_res_0: (&[usize], &[f32]),
    high_res_1: (&[usize], &[f32]),
    mask_input: &[f32],
    has_mask_input: &[f32],
    box_coords: [f32; 4],
    frame_w: u32,
    frame_h: u32,
    options: SamOptions,
) -> Result<Option<SamSegment>, String> {
    let image_embed_t = ort::value::TensorRef::from_array_view((image_embed.0, image_embed.1))
        .map_err(|err| format!("image_embed: {err}"))?;
    let high_res_0_t = ort::value::TensorRef::from_array_view((high_res_0.0, high_res_0.1))
        .map_err(|err| format!("high_res_feats_0: {err}"))?;
    let high_res_1_t = ort::value::TensorRef::from_array_view((high_res_1.0, high_res_1.1))
        .map_err(|err| format!("high_res_feats_1: {err}"))?;
    let mask_input_shape = [1usize, 1, SAM_MASK_INPUT_SIZE, SAM_MASK_INPUT_SIZE];
    let mask_input_t = ort::value::TensorRef::from_array_view((&mask_input_shape[..], mask_input))
        .map_err(|err| format!("mask_input: {err}"))?;
    let has_mask_shape = [1usize];
    let has_mask_t = ort::value::TensorRef::from_array_view((&has_mask_shape[..], has_mask_input))
        .map_err(|err| format!("has_mask_input: {err}"))?;
    let point_coords_t = ort::value::Tensor::from_array((
        [1usize, 2, 2],
        vec![box_coords[0], box_coords[1], box_coords[2], box_coords[3]],
    ))
    .map_err(|err| format!("point_coords: {err}"))?;
    let point_labels_t = ort::value::Tensor::from_array(([1usize, 2], vec![2.0_f32, 3.0_f32]))
        .map_err(|err| format!("point_labels: {err}"))?;

    let outputs = decoder
        .run(ort::inputs![
            "image_embed" => image_embed_t,
            "high_res_feats_0" => high_res_0_t,
            "high_res_feats_1" => high_res_1_t,
            "point_coords" => point_coords_t,
            "point_labels" => point_labels_t,
            "mask_input" => mask_input_t,
            "has_mask_input" => has_mask_t,
        ])
        .map_err(|err| format!("SAM decoder failed: {err}"))?;

    let masks_val = outputs
        .get("masks")
        .ok_or_else(|| "SAM decoder missing 'masks' output.".to_string())?;
    let (mask_shape, mask_data) = masks_val
        .try_extract_tensor::<f32>()
        .map_err(|err| format!("SAM decoder 'masks' failed: {err}"))?;
    if mask_shape.len() != 4 || mask_shape[1] <= 0 || mask_shape[2] <= 0 || mask_shape[3] <= 0 {
        return Err(format!("unexpected SAM masks shape {:?}", mask_shape));
    }
    let num_masks = mask_shape[1] as usize;
    let mask_h = mask_shape[2] as usize;
    let mask_w = mask_shape[3] as usize;
    let plane = mask_h * mask_w;
    if mask_data.len() < num_masks * plane {
        return Err("SAM masks tensor was truncated.".to_string());
    }

    let best_idx = outputs
        .get("iou_predictions")
        .and_then(|val| val.try_extract_tensor::<f32>().ok())
        .map(|(_, scores)| best_mask_index(scores, num_masks))
        .unwrap_or(0);
    let start = best_idx * plane;
    Ok(extract_segment_from_logits(
        &mask_data[start..start + plane],
        mask_w,
        mask_h,
        frame_w,
        frame_h,
        options,
    ))
}

/// Run the SAM 2.1 encoder once on `rgb` and prompt the decoder with each sensor-space box.
/// Returns `None` for any box when SAM is unloaded or a mask contour cannot be extracted.
pub(crate) fn segment_boxes(
    rgb: &[u8],
    width: u32,
    height: u32,
    boxes: &[[i32; 4]],
    options: SamOptions,
) -> Vec<Option<SamSegment>> {
    if boxes.is_empty() || !is_loaded() {
        return vec![None; boxes.len()];
    }
    let started = Instant::now();
    let image_data = match preprocess_image(rgb, width, height) {
        Ok(data) => data,
        Err(err) => {
            eprintln!("warning: {err}");
            return vec![None; boxes.len()];
        }
    };

    let mut guard = lock(&STATE);
    let Some(state) = guard.as_mut() else {
        return vec![None; boxes.len()];
    };
    let (Some(encoder), Some(decoder)) = (state.encoder.as_mut(), state.decoder.as_mut()) else {
        return vec![None; boxes.len()];
    };

    let image_tensor =
        match ort::value::Tensor::from_array(([1usize, 3, SAM_IMAGE_SIZE, SAM_IMAGE_SIZE], image_data)) {
            Ok(tensor) => tensor,
            Err(err) => {
                eprintln!("warning: SAM image tensor failed: {err}");
                return vec![None; boxes.len()];
            }
        };

    let encoded = {
        let outputs = match encoder.run(ort::inputs!["image" => image_tensor]) {
            Ok(outputs) => outputs,
            Err(err) => {
                eprintln!("warning: SAM encoder failed: {err}");
                return vec![None; boxes.len()];
            }
        };
        let embed = owned_f32_tensor(&outputs, "image_embed");
        let hr0 = owned_f32_tensor(&outputs, "high_res_feats_0");
        let hr1 = owned_f32_tensor(&outputs, "high_res_feats_1");
        (embed, hr0, hr1)
    };
    let (Ok((embed_shape, embed_data)), Ok((hr0_shape, hr0_data)), Ok((hr1_shape, hr1_data))) =
        encoded
    else {
        eprintln!("warning: SAM encoder outputs could not be read.");
        return vec![None; boxes.len()];
    };

    let mask_input = vec![0.0f32; SAM_MASK_INPUT_SIZE * SAM_MASK_INPUT_SIZE];
    let has_mask_input = [0.0f32; 1];

    let mut segments = Vec::with_capacity(boxes.len());
    let mut outlined = 0usize;
    for bbox in boxes {
        let Some(coords) = box_prompt_coords(*bbox, width, height) else {
            segments.push(None);
            continue;
        };
        match decode_box_segment(
            decoder,
            (&embed_shape, &embed_data),
            (&hr0_shape, &hr0_data),
            (&hr1_shape, &hr1_data),
            &mask_input,
            &has_mask_input,
            coords,
            width,
            height,
            options,
        ) {
            Ok(Some(seg)) => {
                outlined += 1;
                segments.push(Some(seg));
            }
            Ok(None) => segments.push(None),
            Err(err) => {
                eprintln!("warning: {err}");
                segments.push(None);
            }
        }
    }
    eprintln!(
        "SAM outlined {outlined}/{} boxes in {} ms",
        boxes.len(),
        started.elapsed().as_millis()
    );
    segments
}

#[cfg(test)]
pub(crate) fn outline_boxes(
    rgb: &[u8],
    width: u32,
    height: u32,
    boxes: &[[i32; 4]],
) -> Vec<Option<Vec<[f64; 2]>>> {
    segment_boxes(rgb, width, height, boxes, SamOptions::default())
        .into_iter()
        .map(|segment| segment.map(|seg| seg.outline))
        .collect()
}

#[cfg(test)]
pub(crate) fn lock_for_test() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|err| err.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_model_paths_prefers_bundled_then_app_data_then_crate() {
        let root = std::env::temp_dir().join(format!("ls-vision-sam-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);

        let exe_dir = root.join("app");
        let app_models = root.join("appdata").join("models");
        let manifest = root.join("crate");
        let exe = exe_dir.join("ls-vision.exe");

        std::fs::create_dir_all(exe_dir.join("models")).unwrap();
        std::fs::create_dir_all(&app_models).unwrap();
        std::fs::create_dir_all(manifest.join("models")).unwrap();

        // Fallback to crate models when none exist yet.
        assert_eq!(
            resolve_model_paths(Some(&exe), Some(&app_models), &manifest),
            (
                manifest.join("models").join(ENCODER_FILE),
                manifest.join("models").join(DECODER_FILE),
            )
        );

        // Crate models found when present.
        let crate_enc = manifest.join("models").join(ENCODER_FILE);
        let crate_dec = manifest.join("models").join(DECODER_FILE);
        std::fs::write(&crate_enc, b"crate-enc").unwrap();
        std::fs::write(&crate_dec, b"crate-dec").unwrap();
        assert_eq!(
            resolve_model_paths(Some(&exe), Some(&app_models), &manifest),
            (crate_enc.clone(), crate_dec.clone())
        );

        // App data models win over crate models when both files are present there.
        let app_enc = app_models.join(ENCODER_FILE);
        let app_dec = app_models.join(DECODER_FILE);
        std::fs::write(&app_enc, b"app-enc").unwrap();
        std::fs::write(&app_dec, b"app-dec").unwrap();
        assert_eq!(
            resolve_model_paths(Some(&exe), Some(&app_models), &manifest),
            (app_enc.clone(), app_dec.clone())
        );

        // Bundled models next to the exe win over app data and crate models.
        let bundled_enc = exe_dir.join("models").join(ENCODER_FILE);
        let bundled_dec = exe_dir.join("models").join(DECODER_FILE);
        std::fs::write(&bundled_enc, b"bundled-enc").unwrap();
        std::fs::write(&bundled_dec, b"bundled-dec").unwrap();
        assert_eq!(
            resolve_model_paths(Some(&exe), Some(&app_models), &manifest),
            (bundled_enc, bundled_dec)
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_or_partial_sam_models_leave_sessions_unloaded() {
        let _hold = lock_for_test();
        let root =
            std::env::temp_dir().join(format!("ls-vision-sam-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let enc = root.join(ENCODER_FILE);
        let dec = root.join(DECODER_FILE);

        // (a) Both missing.
        let status = load_from_paths(&enc, &dec);
        assert!(!status.loaded);
        assert!(!status.encoder.loaded);
        assert!(!status.decoder.loaded);
        assert!(status.message.contains("SAM models not found"), "{}", status.message);
        assert_eq!(sam_status(), status);

        // (b) Encoder present, decoder missing.
        std::fs::write(&enc, b"dummy").unwrap();
        let status = load_from_paths(&enc, &dec);
        assert!(!status.loaded);
        assert!(!status.encoder.loaded);
        assert!(!status.decoder.loaded);
        assert!(status.message.contains("SAM models not found"), "{}", status.message);
        assert_eq!(sam_status(), status);

        // (c) Encoder missing, decoder present.
        std::fs::remove_file(&enc).unwrap();
        std::fs::write(&dec, b"dummy").unwrap();
        let status = load_from_paths(&enc, &dec);
        assert!(!status.loaded);
        assert!(!status.encoder.loaded);
        assert!(!status.decoder.loaded);
        assert!(status.message.contains("SAM models not found"), "{}", status.message);
        assert_eq!(sam_status(), status);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn present_sam_models_load_both_sessions_and_report_ports() {
        let _hold = lock_for_test();
        let (enc, dec) = resolve_model_paths(
            std::env::current_exe().ok().as_deref(),
            None,
            Path::new(env!("CARGO_MANIFEST_DIR")),
        );
        if !enc.is_file() || !dec.is_file() {
            eprintln!("skip: SAM 2.1 Base+ files are not in src-tauri/models");
            return;
        }
        let status = load_from_paths(&enc, &dec);
        assert!(status.loaded, "{}", status.message);
        assert!(status.encoder.loaded);
        assert!(status.decoder.loaded);
        assert!(
            status.message.contains("SAM 2.1 Base+ sessions are ready"),
            "{}",
            status.message
        );
        assert!(!status.encoder.inputs.is_empty());
        assert!(!status.encoder.outputs.is_empty());
        assert!(!status.decoder.inputs.is_empty());
        assert!(!status.decoder.outputs.is_empty());
        assert_eq!(sam_status(), status);
    }

    #[test]
    fn box_prompt_coords_scales_orders_and_clamps() {
        assert_eq!(
            box_prompt_coords([1008, 756, 504, 378], 2016, 1512),
            Some([256.0, 256.0, 512.0, 512.0])
        );
        assert_eq!(
            box_prompt_coords([-10, -5, 3000, 2000], 2000, 1000),
            Some([0.0, 0.0, 1024.0, 1024.0])
        );
        assert_eq!(box_prompt_coords([10, 10, 10, 50], 100, 100), None);
        assert_eq!(box_prompt_coords([10, 20, 50, 20], 100, 100), None);
        assert_eq!(box_prompt_coords([10, 20, 50, 60], 0, 100), None);
    }

    #[test]
    fn mask_logits_to_outline_extracts_scaled_polygon() {
        let mut logits = vec![-10.0f32; SAM_MASK_INPUT_SIZE * SAM_MASK_INPUT_SIZE];
        for y in 64..192 {
            for x in 64..192 {
                logits[y * SAM_MASK_INPUT_SIZE + x] = 5.0;
            }
        }
        let outline = mask_logits_to_outline(&logits, SAM_MASK_INPUT_SIZE, SAM_MASK_INPUT_SIZE, 2000, 1000)
            .expect("outline for centered square");
        assert!(outline.len() >= 4, "expected polygon >= 4 points, got {:?}", outline);
        let min_x = outline.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
        let max_x = outline.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
        let min_y = outline.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        let max_y = outline.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
        assert!(min_x > 450.0 && min_x < 550.0, "min_x={min_x}");
        assert!(max_x > 1450.0 && max_x < 1550.0, "max_x={max_x}");
        assert!(min_y > 220.0 && min_y < 280.0, "min_y={min_y}");
        assert!(max_y > 720.0 && max_y < 780.0, "max_y={max_y}");
    }

    #[test]
    fn outline_boxes_returns_none_when_unloaded() {
        let _hold = lock_for_test();
        let missing = std::env::temp_dir().join("ls-vision-sam-unloaded-outline");
        let _ = load_from_paths(&missing.join(ENCODER_FILE), &missing.join(DECODER_FILE));
        assert!(!is_loaded());
        let rgb = vec![128u8; 64 * 64 * 3];
        let out = outline_boxes(&rgb, 64, 64, &[[5, 5, 40, 40], [10, 10, 50, 50]]);
        assert_eq!(out, vec![None, None]);
    }

    #[test]
    fn outline_boxes_produces_contours_on_example3_when_models_present() {
        let _hold = lock_for_test();
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let (enc, dec) = resolve_model_paths(
            std::env::current_exe().ok().as_deref(),
            None,
            &manifest,
        );
        let image_path = manifest
            .parent()
            .expect("project root")
            .join("vision")
            .join("test-images")
            .join("Example3.jpg");
        if !enc.is_file() || !dec.is_file() || !image_path.is_file() {
            eprintln!("skip: SAM models or Example3.jpg not present");
            return;
        }
        let status = load_from_paths(&enc, &dec);
        assert!(status.loaded, "{}", status.message);

        let bytes = std::fs::read(&image_path).unwrap();
        let img = image::load_from_memory(&bytes).unwrap().to_rgb8();
        let width = img.width();
        let height = img.height();
        let rgb = img.into_raw();

        // Two central part-sized prompt boxes on the 2016x1512 bench photo.
        let boxes = [
            [400, 300, 900, 800],
            [950, 400, 1450, 950],
        ];
        let outlines = outline_boxes(&rgb, width, height, &boxes);
        assert_eq!(outlines.len(), 2);
        for (idx, outline) in outlines.iter().enumerate() {
            let poly = outline
                .as_ref()
                .unwrap_or_else(|| panic!("expected SAM outline for box {idx}"));
            assert!(poly.len() >= 3, "box {idx} had < 3 points: {poly:?}");
            assert!(
                poly.iter().all(|[x, y]| {
                    x.is_finite()
                        && y.is_finite()
                        && *x >= 0.0
                        && *x <= f64::from(width)
                        && *y >= 0.0
                        && *y <= f64::from(height)
                }),
                "box {idx} out of frame bounds: {poly:?}"
            );
        }
    }
}
