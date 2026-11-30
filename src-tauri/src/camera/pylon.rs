use std::sync::Mutex;
use std::time::Instant;

use image::RgbImage;

use super::{
    CameraError, ExposureConfig, FocusRequest, FpsMeter, Frame, FrameHandle, InspectionCamera,
    Job, LoadedCameraDriver, Mode, PixelFormat, PylonSettings, lock,
};

struct PylonSession {
    camera: pylon_shimload::InstantCamera,
    grab_result: pylon_shimload::GrabResult,
    pixel_format: String,
    fps: FpsMeter,
}

impl Drop for PylonSession {
    fn drop(&mut self) {
        let _ = self.camera.stop_grabbing();
        let _ = self.camera.close();
    }
}

/// Active Basler Pylon camera loaded at runtime through `pylon-shimload`.
pub struct PylonBackend {
    index: u32,
    settings: Mutex<PylonSettings>,
    session: Mutex<Option<PylonSession>>,
    pub(super) applied: Mutex<Option<i32>>,
}

impl PylonBackend {
    pub fn new(index: u32, settings: PylonSettings) -> Self {
        Self {
            index,
            settings: Mutex::new(settings),
            session: Mutex::new(None),
            applied: Mutex::new(None),
        }
    }

    pub fn enumerate_devices() -> Result<Vec<pylon_shimload::DeviceInfo>, CameraError> {
        pylon_shimload::enumerate_devices()
            .map_err(|err| format_pylon_error("Could not enumerate Basler Pylon devices", err))
    }

    pub fn list_indexes() -> Result<Vec<u32>, String> {
        let devices = Self::enumerate_devices().map_err(String::from)?;
        Ok((0..devices.len() as u32).collect())
    }

    pub(super) fn matches(&self, index: u32, serial: Option<&str>) -> bool {
        let current = lock(&self.settings);
        self.index == index && current.serial.as_deref() == serial
    }

    pub(super) fn ensure_open(&self) -> Result<(), CameraError> {
        let mut guard = lock(&self.session);
        if guard.is_some() {
            return Ok(());
        }
        let settings = lock(&self.settings).clone();
        let devices = Self::enumerate_devices()?;
        let device_info = select_pylon_device(&devices, self.index, settings.serial.as_deref())?;
        let camera = pylon_shimload::create_device(device_info)
            .map_err(|err| format_pylon_error("Could not open Basler Pylon device", err))?;
        camera
            .open()
            .map_err(|err| format_pylon_error("Could not open Basler Pylon camera", err))?;

        let applied_format = {
            let node_map = camera
                .node_map()
                .map_err(|err| format_pylon_error("Could not read Pylon node map", err))?;
            let format = apply_pylon_pixel_format(&node_map, &settings.pixel_format)?;
            if let Err(err) = apply_pylon_exposure(&node_map, f64::from(settings.exposure_time_us), false) {
                eprintln!("Pylon warning (open exposure): {err}");
            }
            if let Err(err) = apply_pylon_gain(&node_map, f64::from(settings.gain_db)) {
                eprintln!("Pylon warning (open gain): {err}");
            }
            format
        };

        let options = pylon_shimload::GrabOptions::default()
            .strategy(pylon_shimload::GrabStrategy::LatestImageOnly);
        camera
            .start_grabbing(&options)
            .map_err(|err| format_pylon_error("Could not start Pylon capture", err))?;
        let grab_result = pylon_shimload::GrabResult::new()
            .map_err(|err| format_pylon_error("Could not allocate Pylon grab buffer", err))?;

        *guard = Some(PylonSession {
            camera,
            grab_result,
            pixel_format: applied_format,
            fps: FpsMeter::new(),
        });
        Ok(())
    }

    fn apply_exposure_us(&self, exposure_us: f64, auto: bool) -> Result<f64, CameraError> {
        self.ensure_open()?;
        let guard = lock(&self.session);
        let session = guard
            .as_ref()
            .ok_or_else(|| CameraError::from("Pylon camera is not open."))?;
        let node_map = session
            .camera
            .node_map()
            .map_err(|err| format_pylon_error("Could not read Pylon node map", err))?;
        apply_pylon_exposure(&node_map, exposure_us, auto)
    }

    fn apply_gain_db(&self, gain_db: f64) -> Result<f64, CameraError> {
        self.ensure_open()?;
        let guard = lock(&self.session);
        let session = guard
            .as_ref()
            .ok_or_else(|| CameraError::from("Pylon camera is not open."))?;
        let node_map = session
            .camera
            .node_map()
            .map_err(|err| format_pylon_error("Could not read Pylon node map", err))?;
        apply_pylon_gain(&node_map, gain_db)
    }

    pub(super) fn sync_settings(&self, next: &PylonSettings) -> Result<(), CameraError> {
        let previous = {
            let mut guard = lock(&self.settings);
            let prev = guard.clone();
            *guard = next.clone();
            prev
        };
        let mut session_guard = lock(&self.session);
        let Some(session) = session_guard.as_mut() else {
            return Ok(());
        };
        if previous.pixel_format != next.pixel_format {
            let _ = session.camera.stop_grabbing();
            {
                let node_map = session
                    .camera
                    .node_map()
                    .map_err(|err| format_pylon_error("Could not read Pylon node map", err))?;
                session.pixel_format = apply_pylon_pixel_format(&node_map, &next.pixel_format)?;
            }
            let options = pylon_shimload::GrabOptions::default()
                .strategy(pylon_shimload::GrabStrategy::LatestImageOnly);
            session
                .camera
                .start_grabbing(&options)
                .map_err(|err| format_pylon_error("Could not restart Pylon capture", err))?;
        }
        let node_map = session
            .camera
            .node_map()
            .map_err(|err| format_pylon_error("Could not read Pylon node map", err))?;
        if (previous.exposure_time_us - next.exposure_time_us).abs() > f32::EPSILON {
            apply_pylon_exposure(&node_map, f64::from(next.exposure_time_us), false)?;
        }
        if (previous.gain_db - next.gain_db).abs() > f32::EPSILON {
            apply_pylon_gain(&node_map, f64::from(next.gain_db))?;
        }
        Ok(())
    }

    pub(super) fn grab_frame(&mut self) -> Result<Frame, String> {
        let image = self.capture_frame().map_err(String::from)?;
        let width = image.width();
        let height = image.height();
        let fps = lock(&self.session)
            .as_ref()
            .and_then(|session| session.fps.measured(Instant::now()));
        Ok(Frame {
            pixels: FrameHandle::owned(image.into_raw()),
            width,
            height,
            format: PixelFormat::Rgb8,
            fps,
        })
    }

    pub(super) fn modes(&mut self) -> Result<Vec<Mode>, String> {
        self.ensure_open().map_err(String::from)?;
        let guard = lock(&self.session);
        let Some(session) = guard.as_ref() else {
            return Ok(Vec::new());
        };
        let node_map = session
            .camera
            .node_map()
            .map_err(|err| String::from(format_pylon_error("Could not read Pylon node map", err)))?;
        let width = node_map
            .integer_node("Width")
            .and_then(|node| node.value())
            .ok()
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(0);
        let height = node_map
            .integer_node("Height")
            .and_then(|node| node.value())
            .ok()
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(0);
        if width == 0 || height == 0 {
            return Ok(Vec::new());
        }
        let fps = node_map
            .float_node("ResultingFrameRate")
            .or_else(|_| node_map.float_node("ResultingFrameRateAbs"))
            .or_else(|_| node_map.float_node("AcquisitionFrameRate"))
            .or_else(|_| node_map.float_node("AcquisitionFrameRateAbs"))
            .and_then(|node| node.value())
            .ok()
            .filter(|rate| rate.is_finite() && *rate > 0.0)
            .unwrap_or(30.0);
        let fps_num = (fps * 1000.0).round().clamp(1.0, u32::MAX as f64) as u32;
        Ok(vec![Mode {
            index: self.index,
            width,
            height,
            fps_num,
            fps_den: 1000,
            format: PixelFormat::Rgb8,
        }])
    }
}

impl InspectionCamera for PylonBackend {
    fn capture_frame(&mut self) -> Result<image::RgbImage, CameraError> {
        self.ensure_open()?;
        let mut guard = lock(&self.session);
        let session = guard
            .as_mut()
            .ok_or_else(|| CameraError::from("Pylon camera is not open."))?;
        let grabbed = session
            .camera
            .retrieve_result(
                5000,
                &mut session.grab_result,
                pylon_shimload::TimeoutHandling::Return,
            )
            .map_err(|err| format_pylon_error("Pylon frame grab failed", err))?;
        if !grabbed {
            return Err("Timed out waiting for a Basler Pylon frame.".into());
        }
        if !session
            .grab_result
            .grab_succeeded()
            .map_err(|err| format_pylon_error("Could not check Pylon grab status", err))?
        {
            let code = session.grab_result.error_code().unwrap_or(0);
            let desc = session
                .grab_result
                .error_description()
                .unwrap_or_else(|_| "Unknown grab error".to_string());
            return Err(format!("Pylon grab error ({code}): {desc}").into());
        }
        let width = session
            .grab_result
            .width()
            .map_err(|err| format_pylon_error("Could not read Pylon frame width", err))?;
        let height = session
            .grab_result
            .height()
            .map_err(|err| format_pylon_error("Could not read Pylon frame height", err))?;
        let stride = session.grab_result.stride().unwrap_or(0);
        let buffer = session
            .grab_result
            .buffer()
            .map_err(|err| format_pylon_error("Could not read Pylon frame buffer", err))?;
        let rgb = pylon_buffer_to_rgb(buffer, width, height, stride, &session.pixel_format)?;
        session.fps.note(Instant::now());
        RgbImage::from_raw(width, height, rgb)
            .ok_or_else(|| "Could not build the Pylon camera image.".into())
    }

    fn set_exposure(&mut self, config: &ExposureConfig) -> Result<(), CameraError> {
        let target_us = exposure_config_to_us(config);
        let applied_us = self.apply_exposure_us(target_us, config.auto)?;
        lock(&self.settings).exposure_time_us = applied_us as f32;
        *lock(&self.applied) = Some((applied_us / 100.0).round() as i32);
        Ok(())
    }

    fn set_gain(&mut self, gain: f32) -> Result<(), CameraError> {
        if !gain.is_finite() {
            return Err("Pylon gain must be a finite number.".into());
        }
        let applied_db = self.apply_gain_db(f64::from(gain))?;
        lock(&self.settings).gain_db = applied_db as f32;
        *lock(&self.applied) = Some(applied_db.round() as i32);
        Ok(())
    }
}

fn format_pylon_error(context: &str, err: pylon_shimload::PylonError) -> CameraError {
    match err {
        pylon_shimload::PylonError::DlOpenFailed { path, source } => CameraError::from(format!(
            "Could not load Pylon runtime shim ({}): {source}. Install the Basler Pylon runtime and place pylon-cabi.dll on PATH or set PYLON_CABI.",
            path.to_string_lossy()
        )),
        pylon_shimload::PylonError::ShimError(shim_err) => CameraError::from(format!(
            "Could not initialize Pylon runtime shim: {shim_err:?}"
        )),
        other => CameraError::from(format!("{context}: {other}")),
    }
}

fn select_pylon_device<'a>(
    devices: &'a [pylon_shimload::DeviceInfo],
    index: u32,
    serial: Option<&str>,
) -> Result<&'a pylon_shimload::DeviceInfo, CameraError> {
    if devices.is_empty() {
        return Err("No Basler Pylon cameras found.".into());
    }
    if let Some(serial) = serial.map(str::trim).filter(|s| !s.is_empty()) {
        for dev in devices {
            if pylon_shimload::HasProperties::property_value(dev, "SerialNumber")
                .ok()
                .as_deref()
                == Some(serial)
            {
                return Ok(dev);
            }
        }
        return Err(format!("Basler Pylon camera with serial {serial} was not found.").into());
    }
    devices.get(index as usize).ok_or_else(|| {
        CameraError::from(format!(
            "Basler Pylon camera index {index} was not found ({} device(s) available).",
            devices.len()
        ))
    })
}

fn apply_pylon_pixel_format(
    node_map: &pylon_shimload::NodeMap<'_>,
    requested: &str,
) -> Result<String, CameraError> {
    let mut enum_node = node_map
        .enum_node("PixelFormat")
        .map_err(|err| format_pylon_error("Could not read Pylon PixelFormat", err))?;
    if let Err(err) = enum_node.set_value(requested) {
        let current = enum_node
            .value()
            .map_err(|_| format_pylon_error("Could not set Pylon PixelFormat", err.clone()))?;
        eprintln!(
            "Pylon warning: camera rejected PixelFormat '{requested}' ({err}); using '{current}'."
        );
        return Ok(current);
    }
    Ok(enum_node
        .value()
        .unwrap_or_else(|_| requested.to_string()))
}

fn apply_pylon_exposure(
    node_map: &pylon_shimload::NodeMap<'_>,
    exposure_us: f64,
    auto: bool,
) -> Result<f64, CameraError> {
    if let Ok(mut auto_node) = node_map.enum_node("ExposureAuto") {
        let mode = if auto { "Continuous" } else { "Off" };
        if let Err(err) = auto_node.set_value(mode) {
            eprintln!("Pylon warning: could not set ExposureAuto={mode}: {err}");
        }
    }
    if auto {
        if let Ok(node) = node_map
            .float_node("ExposureTime")
            .or_else(|_| node_map.float_node("ExposureTimeAbs"))
            && let Ok(value) = node.value()
        {
            return Ok(value);
        }
        return Ok(exposure_us);
    }
    let mut node = node_map
        .float_node("ExposureTime")
        .or_else(|_| node_map.float_node("ExposureTimeAbs"))
        .map_err(|err| format_pylon_error("Could not access Pylon exposure", err))?;
    let clamped = match (node.min(), node.max()) {
        (Ok(min), Ok(max)) if min <= max => exposure_us.clamp(min, max),
        _ => exposure_us,
    };
    node.set_value(clamped)
        .map_err(|err| format_pylon_error("Could not set Pylon exposure", err))?;
    Ok(node.value().unwrap_or(clamped))
}

fn apply_pylon_gain(
    node_map: &pylon_shimload::NodeMap<'_>,
    gain_db: f64,
) -> Result<f64, CameraError> {
    if let Ok(mut auto_node) = node_map.enum_node("GainAuto")
        && let Err(err) = auto_node.set_value("Off")
    {
        eprintln!("Pylon warning: could not set GainAuto=Off: {err}");
    }
    if let Ok(mut node) = node_map.float_node("Gain") {
        let clamped = match (node.min(), node.max()) {
            (Ok(min), Ok(max)) if min <= max => gain_db.clamp(min, max),
            _ => gain_db,
        };
        node.set_value(clamped)
            .map_err(|err| format_pylon_error("Could not set Pylon gain", err))?;
        return Ok(node.value().unwrap_or(clamped));
    }
    let mut raw_node = node_map
        .integer_node("GainRaw")
        .map_err(|err| format_pylon_error("Could not access Pylon gain", err))?;
    let target = gain_db.round() as i64;
    let clamped = match (raw_node.min(), raw_node.max()) {
        (Ok(min), Ok(max)) if min <= max => target.clamp(min, max),
        _ => target,
    };
    raw_node
        .set_value(clamped)
        .map_err(|err| format_pylon_error("Could not set Pylon GainRaw", err))?;
    Ok(raw_node.value().unwrap_or(clamped) as f64)
}

pub(super) fn exposure_config_to_us(config: &ExposureConfig) -> f64 {
    if config.absolute > 0 {
        f64::from(config.absolute) * 100.0
    } else if config.absolute < 0 {
        2.0_f64.powi(config.absolute) * 1_000_000.0
    } else {
        1_000.0
    }
}

#[derive(Clone, Copy)]
enum BayerPattern {
    Rg,
    Bg,
    Gr,
    Gb,
}

fn bayer_color(pattern: BayerPattern, x: usize, y: usize) -> u8 {
    match (pattern, y & 1, x & 1) {
        (BayerPattern::Rg, 0, 0) => 0,
        (BayerPattern::Rg, 0, 1) => 1,
        (BayerPattern::Rg, 1, 0) => 1,
        (BayerPattern::Rg, 1, 1) => 2,
        (BayerPattern::Bg, 0, 0) => 2,
        (BayerPattern::Bg, 0, 1) => 1,
        (BayerPattern::Bg, 1, 0) => 1,
        (BayerPattern::Bg, 1, 1) => 0,
        (BayerPattern::Gr, 0, 0) => 1,
        (BayerPattern::Gr, 0, 1) => 0,
        (BayerPattern::Gr, 1, 0) => 2,
        (BayerPattern::Gr, 1, 1) => 1,
        (BayerPattern::Gb, 0, 0) => 1,
        (BayerPattern::Gb, 0, 1) => 2,
        (BayerPattern::Gb, 1, 0) => 0,
        (BayerPattern::Gb, 1, 1) => 1,
        _ => unreachable!(),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn pylon_buffer_to_rgb(
    buffer: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    pixel_format: &str,
) -> Result<Vec<u8>, CameraError> {
    if width == 0 || height == 0 {
        return Err("Pylon frame has empty dimensions.".into());
    }
    let w = width as usize;
    let h = height as usize;
    let out_len = w
        .checked_mul(h)
        .and_then(|px| px.checked_mul(3))
        .ok_or_else(|| CameraError::from("Pylon frame dimensions overflow."))?;
    let mut rgb = vec![0_u8; out_len];

    match pixel_format {
        "RGB8" | "RGB8Packed" => {
            let row_bytes = w * 3;
            let src_stride = stride.max(row_bytes);
            if buffer.len() < src_stride.saturating_mul(h.saturating_sub(1)) + row_bytes {
                return Err("Pylon RGB8 buffer is shorter than expected.".into());
            }
            for y in 0..h {
                let src_start = y * src_stride;
                let dst_start = y * row_bytes;
                rgb[dst_start..dst_start + row_bytes]
                    .copy_from_slice(&buffer[src_start..src_start + row_bytes]);
            }
        }
        "BGR8" | "BGR8Packed" => {
            let row_bytes = w * 3;
            let src_stride = stride.max(row_bytes);
            if buffer.len() < src_stride.saturating_mul(h.saturating_sub(1)) + row_bytes {
                return Err("Pylon BGR8 buffer is shorter than expected.".into());
            }
            for y in 0..h {
                let src_row = &buffer[y * src_stride..y * src_stride + row_bytes];
                let dst_row = &mut rgb[y * row_bytes..y * row_bytes + row_bytes];
                for x in 0..w {
                    let i = x * 3;
                    dst_row[i] = src_row[i + 2];
                    dst_row[i + 1] = src_row[i + 1];
                    dst_row[i + 2] = src_row[i];
                }
            }
        }
        "Mono8" => {
            let src_stride = stride.max(w);
            if buffer.len() < src_stride.saturating_mul(h.saturating_sub(1)) + w {
                return Err("Pylon Mono8 buffer is shorter than expected.".into());
            }
            for y in 0..h {
                let src_row = &buffer[y * src_stride..y * src_stride + w];
                let dst_row = &mut rgb[y * w * 3..(y + 1) * w * 3];
                for (x, &g) in src_row.iter().enumerate() {
                    let i = x * 3;
                    dst_row[i] = g;
                    dst_row[i + 1] = g;
                    dst_row[i + 2] = g;
                }
            }
        }
        "BayerRG8" | "BayerBG8" | "BayerGR8" | "BayerGB8" => {
            let pattern = match pixel_format {
                "BayerRG8" => BayerPattern::Rg,
                "BayerBG8" => BayerPattern::Bg,
                "BayerGR8" => BayerPattern::Gr,
                "BayerGB8" => BayerPattern::Gb,
                _ => unreachable!(),
            };
            let src_stride = stride.max(w);
            if buffer.len() < src_stride.saturating_mul(h.saturating_sub(1)) + w {
                return Err(format!("Pylon {pixel_format} buffer is shorter than expected.").into());
            }
            let sample = |x: usize, y: usize| -> u16 {
                u16::from(buffer[y * src_stride + x])
            };
            for y in 0..h {
                let ym = y.saturating_sub(1);
                let yp = (y + 1).min(h - 1);
                for x in 0..w {
                    let xm = x.saturating_sub(1);
                    let xp = (x + 1).min(w - 1);
                    let (r, g, b) = match bayer_color(pattern, x, y) {
                        0 => (
                            sample(x, y),
                            (sample(xm, y) + sample(xp, y) + sample(x, ym) + sample(x, yp)) / 4,
                            (sample(xm, ym) + sample(xp, ym) + sample(xm, yp) + sample(xp, yp)) / 4,
                        ),
                        2 => (
                            (sample(xm, ym) + sample(xp, ym) + sample(xm, yp) + sample(xp, yp)) / 4,
                            (sample(xm, y) + sample(xp, y) + sample(x, ym) + sample(x, yp)) / 4,
                            sample(x, y),
                        ),
                        _ => {
                            let h_is_red = bayer_color(pattern, x ^ 1, y) == 0;
                            let h_avg = (sample(xm, y) + sample(xp, y)) / 2;
                            let v_avg = (sample(x, ym) + sample(x, yp)) / 2;
                            if h_is_red {
                                (h_avg, sample(x, y), v_avg)
                            } else {
                                (v_avg, sample(x, y), h_avg)
                            }
                        }
                    };
                    let i = (y * w + x) * 3;
                    rgb[i] = r as u8;
                    rgb[i + 1] = g as u8;
                    rgb[i + 2] = b as u8;
                }
            }
        }
        other => {
            return Err(format!("Unsupported Pylon pixel format: {other}").into());
        }
    }
    Ok(rgb)
}

#[allow(dead_code)]
pub(super) fn ensure_pylon_open<'a>(
    pylon_open: &'a mut Option<PylonBackend>,
    index: u32,
    settings: &PylonSettings,
) -> Result<&'a mut PylonBackend, String> {
    let keep = pylon_open
        .as_ref()
        .is_some_and(|backend| backend.matches(index, settings.serial.as_deref()));
    if !keep {
        *pylon_open = None;
        let backend = PylonBackend::new(index, settings.clone());
        backend.ensure_open().map_err(String::from)?;
        *pylon_open = Some(backend);
    } else if let Some(backend) = pylon_open.as_ref() {
        backend.sync_settings(settings).map_err(String::from)?;
    }
    Ok(pylon_open.as_mut().expect("pylon backend opened"))
}

pub(super) fn handle_pylon_job(
    pylon_open: &mut Option<PylonBackend>,
    driver: &LoadedCameraDriver,
    job: Job,
) {
    match job {
        Job::List(reply) => {
            let _ = reply.send(PylonBackend::list_indexes());
        }
        Job::Modes { index, reply } => {
            let result = ensure_pylon_open(pylon_open, index, &driver.pylon)
                .and_then(|backend| backend.modes());
            if result.is_err() {
                *pylon_open = None;
            }
            let _ = reply.send(result);
        }
        Job::Grab {
            index,
            still: _,
            reply,
        } => {
            let result = ensure_pylon_open(pylon_open, index, &driver.pylon)
                .and_then(|backend| backend.grab_frame());
            if result.is_err() {
                *pylon_open = None;
            }
            let _ = reply.send(result);
        }
        Job::Focus {
            index,
            request,
            reply,
        } => {
            let (auto, focus_abs) = match request {
                FocusRequest::Auto => (true, None),
                FocusRequest::Manual(value) => (false, Some(value as i32)),
            };
            let result = ensure_pylon_open(pylon_open, index, &driver.pylon).and_then(|backend| {
                backend.set_focus(auto, focus_abs).map_err(String::from)
            });
            let _ = reply.send(result);
        }
        Job::Exposure {
            index,
            auto,
            absolute,
            reply,
        } => {
            let result = ensure_pylon_open(pylon_open, index, &driver.pylon).and_then(|backend| {
                backend
                    .set_exposure(&ExposureConfig { auto, absolute })
                    .map_err(String::from)?;
                Ok(lock(&backend.applied).unwrap_or(absolute))
            });
            let _ = reply.send(result);
        }
        Job::Gain { index, gain, reply } => {
            let result = ensure_pylon_open(pylon_open, index, &driver.pylon).and_then(|backend| {
                backend.set_gain(gain).map_err(String::from)?;
                Ok(lock(&backend.applied).unwrap_or_else(|| gain.round() as i32))
            });
            let _ = reply.send(result);
        }
        Job::PylonSettings { settings, reply } => {
            let result = if let Some(backend) = pylon_open.as_ref() {
                backend.sync_settings(&settings).map_err(String::from)
            } else {
                Ok(())
            };
            let _ = reply.send(result);
        }
    }
}
