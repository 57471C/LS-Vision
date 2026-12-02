//! One Windows camera, held open on a single thread.
//!
//! Media Foundation delivers frames on the thread that owns the source
//! reader. List and capture therefore share one worker, and that worker
//! keeps at most one session. Switching cameras shuts the media source
//! down before the next device is activated, so the hardware encoder is
//! free for the new open. Frames arrive through an async source-reader
//! callback. The callback keeps the sample's contiguous media buffer and
//! hands that same buffer to a preview handle and a still handle. It does
//! not copy the pixels. `capture_preview` takes the preview handle, so the
//! next preview waits for a new sample, and it is the only path that
//! encodes a JPEG. `capture_snapshot` clones the still handle, converts
//! those pixels to an RGB `RawFrame`, and stores that frame. It does not
//! empty the preview slot and it does not encode a JPEG. Conversion runs
//! on the command thread, not on the callback or the camera thread.
//! `capture_snapshot` keeps the selected mode. `capture_preview` scales
//! that frame to fit in 1280×720. Those two commands stay the public
//! stream. `InspectionCamera` sits under them: `UvcBackend` applies the
//! saved UVC exposure, focus, white balance, and gain on the open device
//! after the mode is selected and before the first sample. A rejected
//! control is logged and does not stop the stream. Later changes write
//! that same handle and do not pause frame delivery. `PylonBackend` loads
//! the Basler Pylon runtime dynamically via `pylon-shimload` (without
//! compile-time Pylon SDK linking) and implements [`InspectionCamera`].
//! Brightness and contrast are stored by Settings and are not applied here.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine as Base64Engine;
use base64::engine::general_purpose::STANDARD;
use image::RgbImage;
use serde_json::{Value, json};

use crate::local_config;

const JPEG_QUALITY: i32 = 80;
/// Preview JPEGs fit in this box. The reader stays on the selected mode.
const PREVIEW_MAX_WIDTH: u32 = 1280;
const PREVIEW_MAX_HEIGHT: u32 = 720;
const FIRST_FRAME_WAIT: Duration = Duration::from_secs(4);
/// Give the driver time to drop the hardware MFT after `Shutdown`.
const RELEASE_WAIT: Duration = Duration::from_millis(250);
const RESOURCE_CODE: u32 = 0xC00D_3704;

/// Exposure for [`InspectionCamera::set_exposure`].
/// `absolute` is the UVC exposure-time absolute control, in units of 100 µs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExposureConfig {
    pub auto: bool,
    pub absolute: i32,
}

/// Error string for [`InspectionCamera`] and both backends.
///
/// Media Foundation callbacks stay on `windows::core::Result` because the
/// `windows` crate fixes that signature. `set_native_mode` stays on
/// `windows::core::Error` so a resource HRESULT is recognised before the
/// text is shown to the operator.
#[derive(Debug, Clone)]
pub struct CameraError(String);

impl CameraError {
    fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for CameraError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for CameraError {}

impl PartialEq<&str> for CameraError {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl From<&str> for CameraError {
    fn from(message: &str) -> Self {
        Self(message.to_string())
    }
}

impl From<String> for CameraError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<CameraError> for String {
    fn from(error: CameraError) -> Self {
        error.0
    }
}

/// One capture device. The Media Foundation reader still owns the live
/// preview and the snapshot. A backend uses this trait for a still frame
/// and for exposure, gain, focus, and white balance, so a Pylon device can
/// replace the UVC body without a new operator path. Focus and white
/// balance default to no-ops so a backend that does not own those controls
/// can leave them unimplemented.
pub trait InspectionCamera: Send + Sync {
    fn capture_frame(&mut self) -> Result<image::RgbImage, CameraError>;
    fn set_exposure(&mut self, config: &ExposureConfig) -> Result<(), CameraError>;
    fn set_gain(&mut self, gain: f32) -> Result<(), CameraError>;
    /// Pylon inherits this no-op. UVC focus is written on the open device.
    #[allow(dead_code)]
    fn set_focus(&mut self, _auto: bool, _focus_absolute: Option<i32>) -> Result<(), CameraError> {
        Ok(())
    }
    /// Pylon inherits this no-op. UVC white balance is written on the open device.
    #[allow(dead_code)]
    fn set_white_balance(&mut self, _auto: bool, _kelvin: Option<i32>) -> Result<(), CameraError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraDriverKind {
    Uvc,
    Pylon,
}

/// Driver block for the current UVC camera. Focus is the 0–100 slider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvcSettings {
    pub auto_exposure: bool,
    pub exposure_absolute: i32,
    pub auto_focus: bool,
    pub focus_absolute: u32,
    pub auto_white_balance: bool,
    pub white_balance_kelvin: i32,
    pub gain: f32,
}

impl Default for UvcSettings {
    fn default() -> Self {
        Self {
            auto_exposure: false,
            exposure_absolute: 156,
            auto_focus: false,
            focus_absolute: 25,
            auto_white_balance: false,
            white_balance_kelvin: 4500,
            gain: 0.0,
        }
    }
}

/// Loaded for `camera.type = "pylon"`.
#[derive(Debug, Clone, PartialEq)]
pub struct PylonSettings {
    pub exposure_time_us: f32,
    pub gain_db: f32,
    pub pixel_format: String,
    pub serial: Option<String>,
}

impl Default for PylonSettings {
    fn default() -> Self {
        Self {
            exposure_time_us: 15000.0,
            gain_db: 0.0,
            pixel_format: "RGB8".to_string(),
            serial: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedCameraDriver {
    pub kind: CameraDriverKind,
    pub device_index: u32,
    pub uvc: UvcSettings,
    pub pylon: PylonSettings,
}

/// Active UVC camera. Control changes go to the open Media Foundation device.
/// `capture_frame` reads the same still the snapshot stores. It is not the
/// paced preview.
pub struct UvcBackend {
    index: u32,
    settings: UvcSettings,
    applied: Option<i32>,
}

impl UvcBackend {
    pub fn new(index: u32, settings: UvcSettings) -> Self {
        Self {
            index,
            settings,
            applied: None,
        }
    }

    pub fn applied(&self) -> Option<i32> {
        self.applied
    }
}

impl InspectionCamera for UvcBackend {
    fn capture_frame(&mut self) -> Result<image::RgbImage, CameraError> {
        let frame = fetch_frame(self.index, true)?;
        let (mut rgb, mut width, mut height) = use_frame(&frame, rgb_frame)?;
        if rotate_180_for(self.index) {
            rotate_rgb_180(&mut rgb);
        }
        if let Some(roi) = crop_roi_active() {
            let (cropped, cw, ch) = crop_rgb(&rgb, width, height, roi)?;
            rgb = cropped;
            width = cw;
            height = ch;
        }
        RgbImage::from_raw(width, height, rgb)
            .ok_or_else(|| "Could not build the camera image.".into())
    }

    fn set_exposure(&mut self, config: &ExposureConfig) -> Result<(), CameraError> {
        self.settings.auto_exposure = config.auto;
        self.settings.exposure_absolute = config.absolute;
        let applied = apply_exposure(self.index, config.auto, config.absolute)?;
        self.applied = Some(applied);
        Ok(())
    }

    fn set_gain(&mut self, gain: f32) -> Result<(), CameraError> {
        self.settings.gain = gain;
        let applied = apply_gain(self.index, gain)?;
        self.applied = Some(applied);
        Ok(())
    }
}

mod pixels;
mod pylon;

pub use pylon::PylonBackend;
use pixels::{
    crop_rgb, encode_full_preview_cropped, encode_preview_cropped, rgb_frame, rgb_preview_frame,
    rotate_rgb_180, scale_rgb,
};
#[cfg(test)]
use pixels::{
    encode_frame, encode_full_preview, encode_full_preview_oriented, encode_preview,
    encode_preview_oriented, nv12_to_rgb, preview_size, rotate_nv12_180, scale_nv12, yuy2_to_rgb,
};
use pylon::{exposure_config_to_us, handle_pylon_job};
#[cfg(test)]
use pylon::pylon_buffer_to_rgb;

/// The backend named by `camera.type`.
#[allow(dead_code)]
pub fn open_backend(driver: &LoadedCameraDriver) -> Box<dyn InspectionCamera> {
    match driver.kind {
        CameraDriverKind::Uvc => Box::new(UvcBackend::new(driver.device_index, driver.uvc)),
        CameraDriverKind::Pylon => Box::new(PylonBackend::new(driver.device_index, driver.pylon.clone())),
    }
}

struct Frame {
    pixels: FrameHandle,
    width: u32,
    height: u32,
    format: PixelFormat,
    fps: Option<f32>,
}

/// One sample. Owned bytes are used for Pylon frames and tests. On Windows
/// the UVC path holds the Media Foundation buffer and locks it only while encoding.
enum FrameKind {
    Owned(Vec<u8>),
    #[cfg(windows)]
    Media(session::MediaFrame),
}

#[derive(Clone)]
struct FrameHandle {
    kind: Arc<FrameKind>,
}

impl FrameHandle {
    fn owned(bytes: Vec<u8>) -> Self {
        Self {
            kind: Arc::new(FrameKind::Owned(bytes)),
        }
    }

    #[cfg(windows)]
    fn media(frame: session::MediaFrame) -> Self {
        Self {
            kind: Arc::new(FrameKind::Media(frame)),
        }
    }

    #[cfg(test)]
    fn same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.kind, &other.kind)
    }

    /// `use_pixels` must finish with the slice. The media buffer is unlocked
    /// when this returns, and a second caller waits until then.
    fn with_pixels<R>(&self, use_pixels: impl FnOnce(&[u8]) -> R) -> Result<R, String> {
        match self.kind.as_ref() {
            FrameKind::Owned(bytes) => Ok(use_pixels(bytes)),
            #[cfg(windows)]
            FrameKind::Media(frame) => frame.with_pixels(use_pixels),
        }
    }
}

/// Latest sample, as two handles on one buffer. Taking the preview handle
/// does not clear the still, and cloning the still does not clear the preview.
struct FrameSlots {
    preview: Option<FrameHandle>,
    still: Option<FrameHandle>,
}

impl FrameSlots {
    fn publish(&mut self, frame: FrameHandle) {
        self.still = Some(frame.clone());
        self.preview = Some(frame);
    }

    fn take_preview(&mut self) -> Option<FrameHandle> {
        self.preview.take()
    }

    fn copy_still(&self) -> Option<FrameHandle> {
        self.still.clone()
    }

    fn clear(&mut self) {
        self.preview = None;
        self.still = None;
    }
}

enum FocusRequest {
    Manual(u32),
    Auto,
}

enum Job {
    List(Sender<Result<Vec<u32>, String>>),
    Modes {
        index: u32,
        reply: Sender<Result<Vec<Mode>, String>>,
    },
    Grab {
        index: u32,
        still: bool,
        reply: Sender<Result<Frame, String>>,
    },
    Focus {
        index: u32,
        request: FocusRequest,
        reply: Sender<Result<(), String>>,
    },
    Exposure {
        index: u32,
        auto: bool,
        absolute: i32,
        reply: Sender<Result<i32, String>>,
    },
    Gain {
        index: u32,
        gain: f32,
        reply: Sender<Result<i32, String>>,
    },
    PylonSettings {
        settings: PylonSettings,
        reply: Sender<Result<(), String>>,
    },
}

static JOBS: OnceLock<Sender<Job>> = OnceLock::new();

fn jobs() -> &'static Sender<Job> {
    JOBS.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        let _ = thread::Builder::new()
            .name("ls-vision-camera".to_string())
            .spawn(move || camera_loop(rx));
        tx
    })
}

fn camera_loop(incoming: mpsc::Receiver<Job>) {
    let ready = session::startup();
    let mut open: Option<session::Device> = None;
    let mut pylon_open: Option<PylonBackend> = None;
    while let Ok(job) = incoming.recv() {
        let driver = loaded_driver();
        if driver.kind == CameraDriverKind::Pylon {
            if let Some(mut previous) = open.take() {
                previous.shutdown();
            }
            handle_pylon_job(&mut pylon_open, &driver, job);
            continue;
        }
        pylon_open.take();
        if let Err(ref message) = ready {
            let message = message.clone();
            match job {
                Job::List(reply) => {
                    let _ = reply.send(Err(message));
                }
                Job::Modes { reply, .. } => {
                    let _ = reply.send(Err(message));
                }
                Job::Grab { reply, .. } => {
                    let _ = reply.send(Err(message));
                }
                Job::Focus { reply, .. } => {
                    let _ = reply.send(Err(message));
                }
                Job::Exposure { reply, .. } => {
                    let _ = reply.send(Err(message));
                }
                Job::Gain { reply, .. } => {
                    let _ = reply.send(Err(message));
                }
                Job::PylonSettings { reply, .. } => {
                    let _ = reply.send(Ok(()));
                }
            }
            continue;
        }
        match job {
            Job::List(reply) => {
                let _ = reply.send(session::list_indexes());
            }
            Job::Modes { index, reply } => {
                let _ = reply.send(modes_for(&mut open, index));
            }
            Job::Grab {
                index,
                still,
                reply,
            } => {
                let _ = reply.send(grab(&mut open, index, still));
            }
            Job::Focus {
                index,
                request,
                reply,
            } => {
                let _ = reply.send(apply_focus(&mut open, index, request));
            }
            Job::Exposure {
                index,
                auto,
                absolute,
                reply,
            } => {
                let _ = reply.send(apply_exposure_job(&mut open, index, auto, absolute));
            }
            Job::Gain { index, gain, reply } => {
                let _ = reply.send(apply_gain_job(&mut open, index, gain));
            }
            Job::PylonSettings { reply, .. } => {
                let _ = reply.send(Ok(()));
            }
        }
    }
    pylon_open.take();
    if let Some(mut device) = open.take() {
        device.shutdown();
    }
    session::shutdown_platform();
}
#[tauri::command]
pub fn list_cameras() -> Result<Vec<u32>, String> {
    let (tx, rx) = mpsc::channel();
    jobs()
        .send(Job::List(tx))
        .map_err(|_| "Camera thread stopped.".to_string())?;
    rx.recv()
        .map_err(|_| "Camera thread stopped.".to_string())?
}

#[tauri::command]
pub fn list_camera_modes(index: Option<u32>) -> Result<Value, String> {
    let index = index.unwrap_or_else(saved_index);
    if index > 32 {
        return Ok(fail("Camera index must be from 0 to 32."));
    }
    let (tx, rx) = mpsc::channel();
    jobs()
        .send(Job::Modes { index, reply: tx })
        .map_err(|_| "Camera thread stopped.".to_string())?;
    let modes = rx
        .recv()
        .map_err(|_| "Camera thread stopped.".to_string())??;
    let choices = mode_choices(&modes);
    let default_mode = choose_mode(&modes, None);
    let default_id = default_mode.map(mode_id).unwrap_or_default();
    Ok(json!({
        "status": "pass",
        "default": default_id,
        "modes": choices
            .iter()
            .map(|mode| {
                json!({
                    "id": mode_id(*mode),
                    "width": mode.width,
                    "height": mode.height,
                    "fps": (fps_milli(mode) as f64) / 1000.0,
                    "format": mode.format.label(),
                })
            })
            .collect::<Vec<_>>(),
    }))
}

#[tauri::command]
pub fn capture_snapshot(
    index: Option<u32>,
    state: tauri::State<crate::frame::FrameState>,
) -> Result<Value, String> {
    store_still(index, &state.latest)
}

/// Grab one latest frame as RGB for live demo inference.
///
/// Uses `still = true` so `capture_preview`'s slot is never consumed, and keeps
/// `FrameState.latest` untouched for the normal snapshot/barcode flow.
pub(crate) fn grab_live_rgb(
    index: Option<u32>,
    preview_res: bool,
) -> Result<crate::frame::RawFrame, String> {
    let cam_index = index.unwrap_or_else(saved_index);
    if cam_index > 32 {
        return Err("Camera index must be from 0 to 32.".to_string());
    }
    let frame = fetch_frame(cam_index, true)?;
    let crop = crop_roi_active();
    let rotate = rotate_180_for(cam_index);
    let (mut data, mut width, mut height) = if crop.is_some() {
        use_frame(&frame, rgb_frame)?
    } else {
        use_frame(
            &frame,
            if preview_res {
                rgb_preview_frame
            } else {
                rgb_frame
            },
        )?
    };
    if rotate {
        rotate_rgb_180(&mut data);
    }
    if let Some(roi) = crop {
        let (cropped, cw, ch) = crop_rgb(&data, width, height, roi)?;
        data = cropped;
        width = cw;
        height = ch;
        if preview_res {
            let (pw, ph) = pixels::preview_size(width, height);
            if pw != width || ph != height {
                data = scale_rgb(&data, width, height, pw, ph)?;
                width = pw;
                height = ph;
            }
        }
    }
    Ok(crate::frame::RawFrame {
        width,
        height,
        channels: 3,
        data,
        timestamp_ms: timestamp_ms(),
    })
}

/// Copy the still handle, convert it to RGB, and store that frame.
/// The preview slot is left alone. This path does not encode a JPEG.
fn store_still(
    index: Option<u32>,
    latest: &Mutex<Option<crate::frame::RawFrame>>,
) -> Result<Value, String> {
    let cam_index = index.unwrap_or_else(saved_index);
    let frame = match command_frame(Some(cam_index), true) {
        FrameFetch::Ready(frame) => frame,
        FrameFetch::Done(response) => return response,
    };
    let rotate = rotate_180_for(cam_index);
    let crop = crop_roi_active();
    let raw = match use_frame(&frame, rgb_frame) {
        Ok((mut data, mut width, mut height)) => {
            if rotate {
                rotate_rgb_180(&mut data);
            }
            if let Some(roi) = crop {
                match crop_rgb(&data, width, height, roi) {
                    Ok((cropped, cw, ch)) => {
                        data = cropped;
                        width = cw;
                        height = ch;
                    }
                    Err(message) => return Ok(fail(&message)),
                }
            }
            crate::frame::RawFrame {
                width,
                height,
                channels: 3,
                data,
                timestamp_ms: timestamp_ms(),
            }
        }
        Err(message) => return Ok(fail(&message)),
    };
    let body = json!({
        "status": "pass",
        "width": raw.width,
        "height": raw.height,
        "timestamp_ms": raw.timestamp_ms,
    });
    *lock(latest) = Some(raw);
    Ok(body)
}

fn timestamp_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
fn capture_still(index: Option<u32>) -> Result<Value, String> {
    store_still(index, test_latest())
}

#[cfg(test)]
fn test_latest() -> &'static Mutex<Option<crate::frame::RawFrame>> {
    static LATEST: OnceLock<Mutex<Option<crate::frame::RawFrame>>> = OnceLock::new();
    LATEST.get_or_init(|| Mutex::new(None))
}

/// Latest frame, scaled to fit in 1280×720 unless `full_res` is true. The open
/// mode is unchanged, so a later `capture_snapshot` is still the full selected resolution.
#[tauri::command]
pub fn capture_preview(
    index: Option<u32>,
    full_res: Option<bool>,
    ignore_crop: Option<bool>,
) -> Result<Value, String> {
    let cam_index = index.unwrap_or_else(saved_index);
    let frame = match command_frame(Some(cam_index), false) {
        FrameFetch::Ready(frame) => frame,
        FrameFetch::Done(response) => return response,
    };
    let rotate = rotate_180_for(cam_index);
    let crop = if ignore_crop.unwrap_or(false) {
        None
    } else {
        crop_roi_active()
    };
    let full = full_res.unwrap_or(false);
    match use_frame(&frame, |bytes, mode| {
        if full {
            encode_full_preview_cropped(bytes, mode, rotate, crop)
        } else {
            encode_preview_cropped(bytes, mode, rotate, crop)
        }
    }) {
        Ok((jpeg, preview_width, preview_height, full_width, full_height)) => {
            let mut body = snapshot_body(&frame, &jpeg, full_width, full_height);
            if let Some(object) = body.as_object_mut() {
                object.insert("previewWidth".to_string(), json!(preview_width));
                object.insert("previewHeight".to_string(), json!(preview_height));
            }
            Ok(body)
        }
        Err(message) => Ok(fail(&message)),
    }
}

/// Set manual focus on the open camera. `focus` is 0–100. The value is
/// stored only after the camera accepts it. Null stays autofocus.
#[tauri::command]
pub fn set_camera_focus(
    index: Option<u32>,
    focus: u32,
    persist: Option<bool>,
) -> Result<Value, String> {
    let index = index.unwrap_or_else(saved_index);
    if index > 32 {
        return Ok(fail("Camera index must be from 0 to 32."));
    }
    if focus > 100 {
        return Ok(fail("Focus must be from 0 to 100."));
    }
    if let Err(message) = submit_focus(index, FocusRequest::Manual(focus)) {
        return Ok(fail(&message));
    }
    if persist.unwrap_or(true)
        && let Err(message) = remember_focus(index, Some(focus))
    {
        return Ok(fail(&message));
    }
    Ok(json!({
        "status": "pass",
        "index": index,
        "focus": focus,
    }))
}

/// Return the open camera to autofocus and clear the saved manual value.
#[tauri::command]
pub fn set_camera_autofocus(index: Option<u32>) -> Result<Value, String> {
    let index = index.unwrap_or_else(saved_index);
    if index > 32 {
        return Ok(fail("Camera index must be from 0 to 32."));
    }
    if let Err(message) = submit_focus(index, FocusRequest::Auto) {
        return Ok(fail(&message));
    }
    if let Err(message) = remember_focus(index, None) {
        return Ok(fail(&message));
    }
    Ok(json!({
        "status": "pass",
        "index": index,
        "focus": null,
    }))
}

/// Manual exposure on the open camera. The saved value stays the UVC
/// absolute number. `applied` is the value the device accepted.
#[tauri::command]
pub fn set_camera_exposure(
    index: Option<u32>,
    exposure_absolute: i32,
    persist: Option<bool>,
) -> Result<Value, String> {
    let index = index.unwrap_or_else(saved_index);
    if index > 32 {
        return Ok(fail("Camera index must be from 0 to 32."));
    }
    if !(-13..=20_000).contains(&exposure_absolute) {
        return Ok(fail("Exposure must be from -13 to 20000."));
    }
    let persist = persist.unwrap_or(true);
    let driver = loaded_driver();
    if driver.kind == CameraDriverKind::Pylon {
        let applied = match apply_exposure(index, false, exposure_absolute) {
            Ok(applied) => applied,
            Err(message) => return Ok(fail(&message)),
        };
        if persist {
            let exposure_us = exposure_config_to_us(&ExposureConfig {
                auto: false,
                absolute: exposure_absolute,
            }) as f32;
            if let Err(message) = remember_pylon(|settings| {
                settings.insert("exposureTimeUs".to_string(), json!(exposure_us));
            }) {
                return Ok(fail(&message));
            }
        }
        return Ok(json!({
            "status": "pass",
            "index": index,
            "exposureAbsolute": exposure_absolute,
            "autoExposure": false,
            "applied": applied,
        }));
    }
    let mut backend = UvcBackend::new(index, driver.uvc);
    if let Err(error) = backend.set_exposure(&ExposureConfig {
        auto: false,
        absolute: exposure_absolute,
    }) {
        return Ok(fail(error.as_str()));
    }
    if persist && let Err(message) = remember_uvc_exposure(exposure_absolute) {
        return Ok(fail(&message));
    }
    Ok(json!({
        "status": "pass",
        "index": index,
        "exposureAbsolute": exposure_absolute,
        "autoExposure": false,
        "applied": backend.applied(),
    }))
}

/// Manual gain on the open camera. The number is the UVC gain control.
#[tauri::command]
pub fn set_camera_gain(
    index: Option<u32>,
    gain: f32,
    persist: Option<bool>,
) -> Result<Value, String> {
    let index = index.unwrap_or_else(saved_index);
    if index > 32 {
        return Ok(fail("Camera index must be from 0 to 32."));
    }
    if !gain.is_finite() || !(0.0..=255.0).contains(&gain) {
        return Ok(fail("Gain must be from 0 to 255."));
    }
    let persist = persist.unwrap_or(true);
    let driver = loaded_driver();
    if driver.kind == CameraDriverKind::Pylon {
        let gain_db = gain.clamp(0.0, 48.0);
        let applied = match apply_gain(index, gain_db) {
            Ok(applied) => applied,
            Err(message) => return Ok(fail(&message)),
        };
        if persist
            && let Err(message) = remember_pylon(|settings| {
                settings.insert("gainDb".to_string(), json!(gain_db));
            })
        {
            return Ok(fail(&message));
        }
        return Ok(json!({
            "status": "pass",
            "index": index,
            "gain": json_gain(gain_db),
            "applied": applied,
        }));
    }
    let mut backend = UvcBackend::new(index, driver.uvc);
    if let Err(error) = backend.set_gain(gain) {
        return Ok(fail(error.as_str()));
    }
    if persist && let Err(message) = remember_uvc_gain(gain) {
        return Ok(fail(&message));
    }
    Ok(json!({
        "status": "pass",
        "index": index,
        "gain": json_gain(gain),
        "applied": backend.applied(),
    }))
}

/// Persist `exposure_absolute` (or `exposure_time_us` for Pylon) and `gain` for `index`
/// and reapply both to the open device.
#[tauri::command]
pub fn save_camera_exposure_gain(
    index: Option<u32>,
    exposure_absolute: Option<i32>,
    gain: f32,
    exposure_time_us: Option<f32>,
) -> Result<Value, String> {
    let index = index.unwrap_or_else(saved_index);
    if index > 32 {
        return Ok(fail("Camera index must be from 0 to 32."));
    }
    if !gain.is_finite() || !(0.0..=255.0).contains(&gain) {
        return Ok(fail("Gain must be from 0 to 255."));
    }
    let driver = loaded_driver();
    if driver.kind == CameraDriverKind::Pylon {
        let exp_us = if let Some(us) = exposure_time_us {
            if !us.is_finite() || !(1.0..=1_000_000.0).contains(&us) {
                return Ok(fail("Pylon exposure time must be from 1 to 1000000 µs."));
            }
            us
        } else {
            let abs = exposure_absolute.unwrap_or(driver.uvc.exposure_absolute);
            if !(-13..=20_000).contains(&abs) {
                return Ok(fail("Exposure must be from -13 to 20000."));
            }
            exposure_config_to_us(&ExposureConfig {
                auto: false,
                absolute: abs,
            }) as f32
        };
        let gain_db = gain.clamp(0.0, 48.0);
        if let Err(message) = remember_pylon_exposure_gain(exp_us, gain_db) {
            return Ok(fail(&message));
        }
        let mut settings = driver.pylon;
        settings.exposure_time_us = exp_us;
        settings.gain_db = gain_db;
        let mut warning = Value::Null;
        let (tx, rx) = mpsc::channel();
        if jobs()
            .send(Job::PylonSettings {
                settings,
                reply: tx,
            })
            .is_err()
        {
            warning = json!("Camera thread stopped.");
        } else {
            match rx.recv() {
                Ok(Ok(())) => {}
                Ok(Err(message)) => warning = json!(message),
                Err(_) => warning = json!("Camera thread stopped."),
            }
        }
        return Ok(json!({
            "status": "pass",
            "index": index,
            "exposureAbsolute": exp_us,
            "gain": gain_db,
            "appliedExposure": exp_us,
            "appliedGain": gain_db,
            "pylonSettings": {
                "exposureTimeUs": exp_us,
                "gainDb": gain_db,
            },
            "warning": warning,
        }));
    }
    let exposure_absolute = exposure_absolute.unwrap_or(driver.uvc.exposure_absolute);
    if !(-13..=20_000).contains(&exposure_absolute) {
        return Ok(fail("Exposure must be from -13 to 20000."));
    }
    if let Err(message) = remember_exposure_gain(index, exposure_absolute, gain, false) {
        return Ok(fail(&message));
    }
    let mut warnings = Vec::new();
    let mut backend = UvcBackend::new(index, driver.uvc);
    let applied_exposure = match backend.set_exposure(&ExposureConfig {
        auto: false,
        absolute: exposure_absolute,
    }) {
        Ok(()) => backend.applied(),
        Err(error) => {
            warnings.push(error.0);
            None
        }
    };
    let applied_gain = match backend.set_gain(gain) {
        Ok(()) => backend.applied(),
        Err(error) => {
            warnings.push(error.0);
            None
        }
    };
    let warning = if warnings.is_empty() {
        Value::Null
    } else {
        json!(warnings.join(" "))
    };
    Ok(json!({
        "status": "pass",
        "index": index,
        "exposureAbsolute": exposure_absolute,
        "gain": json_gain(gain),
        "appliedExposure": applied_exposure,
        "appliedGain": applied_gain,
        "pylonSettings": Value::Null,
        "warning": warning,
    }))
}

/// Apply `pylonSettings` to an open Pylon stream without restarting it
/// (unless `pixelFormat` changed). Safe when no Pylon camera is open yet.
#[tauri::command]
pub fn apply_pylon_settings(
    exposure_time_us: f32,
    gain_db: f32,
    pixel_format: String,
) -> Result<Value, String> {
    if !exposure_time_us.is_finite() || !(1.0..=1_000_000.0).contains(&exposure_time_us) {
        return Ok(fail("Pylon exposure time must be from 1 to 1000000 µs."));
    }
    if !gain_db.is_finite() || !(0.0..=48.0).contains(&gain_db) {
        return Ok(fail("Pylon gain must be from 0 to 48 dB."));
    }
    let pixel_format = pixel_format.trim().to_string();
    if pixel_format.is_empty() || pixel_format.len() > 32 {
        return Ok(fail("Choose a valid Pylon pixel format."));
    }
    let mut settings = loaded_driver().pylon;
    settings.exposure_time_us = exposure_time_us;
    settings.gain_db = gain_db;
    settings.pixel_format = pixel_format.clone();
    let (tx, rx) = mpsc::channel();
    jobs()
        .send(Job::PylonSettings {
            settings,
            reply: tx,
        })
        .map_err(|_| "Camera thread stopped.".to_string())?;
    match rx.recv() {
        Ok(Ok(())) => Ok(json!({
            "status": "pass",
            "exposureTimeUs": exposure_time_us,
            "gainDb": gain_db,
            "pixelFormat": pixel_format,
        })),
        Ok(Err(message)) => Ok(fail(&message)),
        Err(_) => Err("Camera thread stopped.".to_string()),
    }
}

/// A frame ready to encode, or the command result to return immediately.
enum FrameFetch {
    Ready(Frame),
    Done(Result<Value, String>),
}

fn command_frame(index: Option<u32>, still: bool) -> FrameFetch {
    let index = index.unwrap_or_else(saved_index);
    if index > 32 {
        return FrameFetch::Done(Ok(fail("Camera index must be from 0 to 32.")));
    }
    match fetch_frame(index, still) {
        Ok(frame) => FrameFetch::Ready(frame),
        Err(message) if message == "Camera thread stopped." => FrameFetch::Done(Err(message)),
        Err(message) => FrameFetch::Done(Ok(fail(&message))),
    }
}

fn fetch_frame(index: u32, still: bool) -> Result<Frame, String> {
    let (tx, rx) = mpsc::channel();
    jobs()
        .send(Job::Grab {
            index,
            still,
            reply: tx,
        })
        .map_err(|_| "Camera thread stopped.".to_string())?;
    match rx.recv() {
        Ok(frame) => frame,
        Err(_) => Err("Camera thread stopped.".to_string()),
    }
}

fn use_frame<T>(
    frame: &Frame,
    encode: impl FnOnce(&[u8], Mode) -> Result<T, String>,
) -> Result<T, String> {
    let mode = frame_mode(frame);
    frame.pixels.with_pixels(|bytes| encode(bytes, mode))?
}

fn frame_mode(frame: &Frame) -> Mode {
    Mode {
        index: 0,
        width: frame.width,
        height: frame.height,
        fps_num: 0,
        fps_den: 1,
        format: frame.format,
    }
}

fn snapshot_body(frame: &Frame, jpeg: &[u8], width: u32, height: u32) -> Value {
    json!({
        "status": "pass",
        "snapshot": false,
        "image": format!("data:image/jpeg;base64,{}", STANDARD.encode(jpeg)),
        "width": width,
        "height": height,
        "format": frame.format.label(),
        "fps": frame.fps,
    })
}

fn modes_for(open: &mut Option<session::Device>, index: u32) -> Result<Vec<Mode>, String> {
    if let Some(device) = open.as_ref()
        && device.index() == index
    {
        let modes = device.modes();
        if !modes.is_empty() {
            return Ok(modes);
        }
    }
    if let Some(mut previous) = open.take() {
        previous.shutdown();
    }
    session::probe_modes(index)
}

fn grab(open: &mut Option<session::Device>, index: u32, still: bool) -> Result<Frame, String> {
    let opened = ensure_device(open, index)?;
    if opened {
        apply_open_controls(open);
    }
    match take_frame(open.as_ref().expect("camera was opened"), still) {
        Ok(frame) => Ok(frame),
        Err(message) if is_resource(&message) => {
            if let Some(mut previous) = open.take() {
                previous.shutdown();
            }
            *open = Some(session::open_device(index, saved_resolution())?);
            apply_open_controls(open);
            take_frame(open.as_ref().expect("camera was reopened"), still)
        }
        Err(message) => {
            if let Some(mut previous) = open.take() {
                previous.shutdown();
            }
            Err(message)
        }
    }
}

/// Open this camera when the current session is a different device or mode.
/// Returns true when a new session was opened. A focus change uses this
/// without applying the previously saved focus first.
fn ensure_device(open: &mut Option<session::Device>, index: u32) -> Result<bool, String> {
    let wanted = saved_resolution();
    let keep = open
        .as_ref()
        .is_some_and(|device| device.index() == index && device.serves(wanted));
    if keep {
        return Ok(false);
    }
    if let Some(mut previous) = open.take() {
        previous.shutdown();
    }
    *open = Some(session::open_device(index, wanted)?);
    Ok(true)
}

/// UVC settings on an open reader. Called again after `open_device` returns
/// so a driver that only accepts controls once streaming has started still
/// receives them. The first write happens inside `try_open`, before
/// `ReadSample`. A rejected control is logged and does not stop the stream.
/// Pylon never opens this reader.
fn apply_open_controls(open: &mut Option<session::Device>) {
    let Some(device) = open.as_ref() else {
        return;
    };
    apply_device_controls(device, "open");
}

fn apply_device_controls(device: &session::Device, phase: &str) {
    let driver = loaded_driver();
    if driver.kind != CameraDriverKind::Uvc {
        return;
    }
    let Some(settings) = uvc_controls_for_open(&driver, stored_focus_for(device.index())) else {
        return;
    };
    if let Err(message) = device.apply_uvc(&settings, phase) {
        eprintln!("UVC warning ({phase}): {message}");
    }
}

fn submit_focus(index: u32, request: FocusRequest) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    jobs()
        .send(Job::Focus {
            index,
            request,
            reply: tx,
        })
        .map_err(|_| "Camera thread stopped.".to_string())?;
    rx.recv()
        .map_err(|_| "Camera thread stopped.".to_string())?
}

fn apply_exposure(index: u32, auto: bool, absolute: i32) -> Result<i32, String> {
    let (tx, rx) = mpsc::channel();
    jobs()
        .send(Job::Exposure {
            index,
            auto,
            absolute,
            reply: tx,
        })
        .map_err(|_| "Camera thread stopped.".to_string())?;
    rx.recv()
        .map_err(|_| "Camera thread stopped.".to_string())?
}

fn apply_gain(index: u32, gain: f32) -> Result<i32, String> {
    let (tx, rx) = mpsc::channel();
    jobs()
        .send(Job::Gain {
            index,
            gain,
            reply: tx,
        })
        .map_err(|_| "Camera thread stopped.".to_string())?;
    rx.recv()
        .map_err(|_| "Camera thread stopped.".to_string())?
}

fn apply_exposure_job(
    open: &mut Option<session::Device>,
    index: u32,
    auto: bool,
    absolute: i32,
) -> Result<i32, String> {
    let opened = ensure_device(open, index)?;
    if opened {
        apply_open_controls(open);
    }
    let device = open.as_ref().expect("camera was opened");
    let applied = device.set_exposure_control(auto, absolute)?;
    if !auto {
        log_if_clamped("exposure", i64::from(absolute), applied);
    }
    Ok(applied)
}

fn apply_gain_job(
    open: &mut Option<session::Device>,
    index: u32,
    gain: f32,
) -> Result<i32, String> {
    let opened = ensure_device(open, index)?;
    if opened {
        apply_open_controls(open);
    }
    let device = open.as_ref().expect("camera was opened");
    let applied = device.set_gain_control(gain)?;
    if gain.is_finite() {
        log_if_clamped("gain", i64::from(gain.round() as i32), applied);
    }
    Ok(applied)
}

fn apply_focus(
    open: &mut Option<session::Device>,
    index: u32,
    request: FocusRequest,
) -> Result<(), String> {
    let opened = ensure_device(open, index)?;
    if opened {
        apply_open_controls(open);
    }
    let device = open.as_ref().expect("camera was opened");
    match request {
        FocusRequest::Manual(focus) => {
            let applied = device.set_focus(focus)?;
            log_if_clamped("focus", i64::from(focus), applied);
            Ok(())
        }
        FocusRequest::Auto => device.set_autofocus(),
    }
}

fn take_frame(device: &session::Device, still: bool) -> Result<Frame, String> {
    let pixels = if still {
        device.copy_still(FIRST_FRAME_WAIT)?
    } else {
        device.wait_frame(FIRST_FRAME_WAIT)?
    };
    let mode = device.mode();
    Ok(Frame {
        pixels,
        width: mode.width,
        height: mode.height,
        format: mode.format,
        fps: device.fps().map(round_fps),
    })
}

fn fail(message: &str) -> Value {
    json!({
        "status": "fail",
        "snapshot": false,
        "message": message,
    })
}

fn saved_index() -> u32 {
    let Ok(root) = local_config::project_root() else {
        return 0;
    };
    let Ok(config) = local_config::load_document(&root) else {
        return 0;
    };
    config.get("camera").map(camera_device_index).unwrap_or(0)
}

/// `index` is the camera Settings selects. `deviceIndex` is the driver field
/// and is used when `index` is absent. The two stay equal when Settings saves.
pub fn camera_device_index(camera: &Value) -> u32 {
    json_index(camera.get("index"))
        .or_else(|| json_index(camera.get("deviceIndex")))
        .unwrap_or(0)
}

fn json_index(value: Option<&Value>) -> Option<u32> {
    value
        .and_then(|value| value.as_u64())
        .and_then(|index| u32::try_from(index).ok())
        .filter(|index| *index <= 32)
}

fn loaded_driver() -> LoadedCameraDriver {
    let camera = local_config::project_root()
        .ok()
        .and_then(|root| local_config::load_document(&root).ok())
        .and_then(|config| config.get("camera").cloned())
        .unwrap_or_else(|| json!({}));
    load_camera_driver(&camera)
}

/// Read `camera.type` and the matching settings object.
/// A missing type is UVC. Unknown text is UVC so an old file still opens.
/// The other block is parsed and left unused by the open path.
pub fn load_camera_driver(camera: &Value) -> LoadedCameraDriver {
    let kind = match camera.get("type").and_then(Value::as_str) {
        Some("pylon") => CameraDriverKind::Pylon,
        _ => CameraDriverKind::Uvc,
    };
    let device_index = camera_device_index(camera);
    let mut uvc = read_uvc_settings(camera.get("uvcSettings"));
    if let Some(record) = camera
        .get("byIndex")
        .and_then(Value::as_object)
        .and_then(|by_index| by_index.get(&device_index.to_string()))
        .and_then(Value::as_object)
    {
        if let Some(exp) = record
            .get("exposureAbsolute")
            .and_then(Value::as_i64)
            .and_then(|value| i32::try_from(value).ok())
            .filter(|value| (-13..=20_000).contains(value))
        {
            uvc.auto_exposure = false;
            uvc.exposure_absolute = exp;
        }
        if let Some(gain) = record
            .get("gain")
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite() && (0.0..=255.0).contains(value))
        {
            uvc.gain = gain as f32;
        }
    }
    LoadedCameraDriver {
        kind,
        device_index,
        uvc,
        pylon: read_pylon_settings(camera.get("pylonSettings")),
    }
}

/// Settings to push when a UVC reader opens. `None` when this camera is not UVC.
pub fn uvc_controls_for_open(
    driver: &LoadedCameraDriver,
    stored_focus: Option<u32>,
) -> Option<UvcSettings> {
    if driver.kind != CameraDriverKind::Uvc {
        return None;
    }
    let mut settings = driver.uvc;
    if let Some(focus) = stored_focus {
        settings.auto_focus = false;
        settings.focus_absolute = focus;
    }
    Some(settings)
}

fn read_uvc_settings(value: Option<&Value>) -> UvcSettings {
    let Some(value) = value.filter(|value| value.is_object()) else {
        return UvcSettings::default();
    };
    let defaults = UvcSettings::default();
    UvcSettings {
        auto_exposure: bool_field(value, "autoExposure", defaults.auto_exposure),
        exposure_absolute: i32_field(
            value,
            "exposureAbsolute",
            defaults.exposure_absolute,
            -13,
            20_000,
        ),
        auto_focus: bool_field(value, "autoFocus", defaults.auto_focus),
        focus_absolute: u32_field(value, "focusAbsolute", defaults.focus_absolute, 0, 100),
        auto_white_balance: bool_field(value, "autoWhiteBalance", defaults.auto_white_balance),
        white_balance_kelvin: i32_field(
            value,
            "whiteBalanceKelvin",
            defaults.white_balance_kelvin,
            1_000,
            15_000,
        ),
        gain: f32_field(value, "gain", defaults.gain, 0.0, 255.0),
    }
}

fn read_pylon_settings(value: Option<&Value>) -> PylonSettings {
    let Some(value) = value.filter(|value| value.is_object()) else {
        return PylonSettings::default();
    };
    let defaults = PylonSettings::default();
    let pixel_format = value
        .get("pixelFormat")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty() && text.len() <= 32)
        .unwrap_or(defaults.pixel_format.as_str())
        .to_string();
    let serial = value
        .get("serial")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty() && text.len() <= 64)
        .map(str::to_string);
    PylonSettings {
        exposure_time_us: f32_field(
            value,
            "exposureTimeUs",
            defaults.exposure_time_us,
            1.0,
            1_000_000.0,
        ),
        gain_db: f32_field(value, "gainDb", defaults.gain_db, 0.0, 48.0),
        pixel_format,
        serial,
    }
}

fn bool_field(value: &Value, name: &str, default: bool) -> bool {
    value.get(name).and_then(Value::as_bool).unwrap_or(default)
}

fn i32_field(value: &Value, name: &str, default: i32, min: i32, max: i32) -> i32 {
    let Some(number) = value.get(name).and_then(Value::as_i64) else {
        return default;
    };
    i32::try_from(number)
        .ok()
        .filter(|number| (min..=max).contains(number))
        .unwrap_or(default)
}

fn u32_field(value: &Value, name: &str, default: u32, min: u32, max: u32) -> u32 {
    let Some(number) = value.get(name).and_then(Value::as_u64) else {
        return default;
    };
    u32::try_from(number)
        .ok()
        .filter(|number| (min..=max).contains(number))
        .unwrap_or(default)
}

fn f32_field(value: &Value, name: &str, default: f32, min: f32, max: f32) -> f32 {
    let Some(number) = value.get(name).and_then(Value::as_f64) else {
        return default;
    };
    if !number.is_finite() {
        return default;
    }
    let number = number as f32;
    if (min..=max).contains(&number) {
        number
    } else {
        default
    }
}

fn default_uvc_value() -> Value {
    let settings = UvcSettings::default();
    json!({
        "autoExposure": settings.auto_exposure,
        "exposureAbsolute": settings.exposure_absolute,
        "autoFocus": settings.auto_focus,
        "focusAbsolute": settings.focus_absolute,
        "autoWhiteBalance": settings.auto_white_balance,
        "whiteBalanceKelvin": settings.white_balance_kelvin,
        "gain": json_gain(settings.gain),
    })
}

fn default_pylon_value() -> Value {
    let settings = PylonSettings::default();
    json!({
        "exposureTimeUs": settings.exposure_time_us,
        "gainDb": settings.gain_db,
        "pixelFormat": settings.pixel_format,
    })
}

fn json_gain(gain: f32) -> Value {
    if gain.is_finite() && gain.fract() == 0.0 {
        json!(gain as i32)
    } else {
        json!(gain)
    }
}

/// One control in the open log. A driver value that differs from the request
/// is the value that was written, including the exposure log2 conversion.
fn control_note(label: &str, requested: i64, applied: i32) -> String {
    if requested == i64::from(applied) {
        format!("{label} {applied}")
    } else {
        format!("{label} {requested} applied as {applied}")
    }
}

fn log_if_clamped(label: &str, requested: i64, applied: i32) {
    if requested != i64::from(applied) {
        eprintln!("UVC controls: {}", control_note(label, requested, applied));
    }
}

/// Align `value` to `step` inside `min..=max`. Steps use the distance from `min`.
pub(crate) fn snap_control_value(value: i32, min: i32, max: i32, step: i32) -> i32 {
    if max < min {
        return min;
    }
    let step = if step <= 0 { 1 } else { step };
    let value = value.clamp(min, max);
    let offset = value.saturating_sub(min);
    let aligned = offset - offset.rem_euclid(step);
    min.saturating_add(aligned)
}

/// UVC exposure absolute is 100 µs per step. DirectShow often stores the same
/// control as log2(seconds). A value already inside the device range is used.
/// A positive absolute against a negative log2 range is converted, then snapped.
pub(crate) fn exposure_device_value(absolute: i32, min: i32, max: i32, step: i32) -> i32 {
    if (min..=max).contains(&absolute) {
        return snap_control_value(absolute, min, max, step);
    }
    if max <= 0 && min < 0 && absolute > 0 {
        let seconds = f64::from(absolute) * 1.0e-4;
        if seconds > 0.0 {
            let log2 = seconds.log2().round() as i32;
            return snap_control_value(log2, min, max, step);
        }
    }
    snap_control_value(absolute, min, max, step)
}

pub(crate) fn gain_device_value(gain: f32, min: i32, max: i32, step: i32) -> i32 {
    if !gain.is_finite() {
        return snap_control_value(min, min, max, step);
    }
    let value = gain.round() as i32;
    snap_control_value(value, min, max, step)
}

pub(crate) fn white_balance_device_value(
    kelvin: i32,
    min: i32,
    max: i32,
    step: i32,
) -> Result<i32, String> {
    let kelvin_range = max >= 2_000 && min < max;
    if kelvin_range || (min..=max).contains(&kelvin) {
        return Ok(snap_control_value(kelvin, min, max, step));
    }
    Err(format!(
        "White balance range {min}..{max} does not accept {kelvin} K."
    ))
}

fn remember_uvc_exposure(absolute: i32) -> Result<(), String> {
    remember_uvc(|settings| {
        settings.insert("autoExposure".to_string(), json!(false));
        settings.insert("exposureAbsolute".to_string(), json!(absolute));
    })
}

fn remember_uvc_gain(gain: f32) -> Result<(), String> {
    remember_uvc(|settings| {
        settings.insert("gain".to_string(), json_gain(gain));
    })
}

fn remember_pylon(update: impl FnOnce(&mut serde_json::Map<String, Value>)) -> Result<(), String> {
    let root = local_config::project_root()?;
    let mut config = local_config::load_document(&root)?;
    {
        let Some(document) = config.as_object_mut() else {
            return Err("Config must be a JSON object.".to_string());
        };
        if document
            .get("camera")
            .is_some_and(|camera| !camera.is_object())
        {
            return Err("Camera settings must be a JSON object.".to_string());
        }
        let camera = document
            .entry("camera")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("camera object");
        let _ = uvc_object_mut(camera);
        let settings = camera
            .entry("pylonSettings")
            .or_insert_with(default_pylon_value);
        if !settings.is_object() {
            *settings = default_pylon_value();
        }
        update(settings.as_object_mut().expect("pylon settings"));
    }
    local_config::save_document(&root, &config)
}

fn remember_uvc(update: impl FnOnce(&mut serde_json::Map<String, Value>)) -> Result<(), String> {
    let root = local_config::project_root()?;
    let mut config = local_config::load_document(&root)?;
    {
        let Some(document) = config.as_object_mut() else {
            return Err("Config must be a JSON object.".to_string());
        };
        if document
            .get("camera")
            .is_some_and(|camera| !camera.is_object())
        {
            return Err("Camera settings must be a JSON object.".to_string());
        }
        let camera = document
            .entry("camera")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("camera object");
        let settings = uvc_object_mut(camera);
        update(settings);
    }
    local_config::save_document(&root, &config)
}

fn uvc_object_mut(
    camera: &mut serde_json::Map<String, Value>,
) -> &mut serde_json::Map<String, Value> {
    if camera.get("type").and_then(Value::as_str).is_none() {
        camera.insert("type".to_string(), json!("uvc"));
    }
    if !camera.get("pylonSettings").is_some_and(Value::is_object) {
        camera.insert("pylonSettings".to_string(), default_pylon_value());
    }
    let settings = camera
        .entry("uvcSettings")
        .or_insert_with(default_uvc_value);
    if !settings.is_object() {
        *settings = default_uvc_value();
    }
    settings.as_object_mut().expect("uvc settings")
}

fn touch_uvc_focus(camera: &mut serde_json::Map<String, Value>, focus: Option<u32>) {
    let settings = uvc_object_mut(camera);
    match focus {
        Some(value) => {
            settings.insert("autoFocus".to_string(), json!(false));
            settings.insert("focusAbsolute".to_string(), json!(value));
        }
        None => {
            settings.insert("autoFocus".to_string(), json!(true));
        }
    }
}

fn saved_resolution() -> Option<Requested> {
    let root = local_config::project_root().ok()?;
    let config = local_config::load_document(&root).ok()?;
    let text = config
        .get("camera")
        .and_then(|camera| camera.get("resolution"))
        .and_then(|value| value.as_str())
        .unwrap_or("");
    parse_resolution(text)
}

/// Map a 0–100 slider onto the camera range. 0 is `min`. 100 is the highest
/// step-aligned value that is still at most `max`. A step of 0 or less is 1.
fn focus_device_value(percent: u32, min: i32, max: i32, step: i32) -> i32 {
    if max <= min {
        return min;
    }
    let percent = i64::from(percent.min(100));
    let step = i64::from(if step <= 0 { 1 } else { step });
    let min = i64::from(min);
    let max = i64::from(max);
    let span = max - min;
    let target = min + span * percent / 100;
    let offset = target - min;
    let aligned = min + offset - offset.rem_euclid(step);
    let max_offset = max - min;
    let aligned_max = min + max_offset - max_offset.rem_euclid(step);
    aligned.min(aligned_max) as i32
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CropRoi {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub(crate) fn parse_crop_roi(value: &Value) -> Option<CropRoi> {
    let map = value.as_object()?;
    let x = map.get("x")?.as_f64()?;
    let y = map.get("y")?.as_f64()?;
    let w = map.get("w")?.as_f64()?;
    let h = map.get("h")?.as_f64()?;
    if ![x, y, w, h].into_iter().all(f64::is_finite) {
        return None;
    }
    if x < 0.0 || y < 0.0 || w < 0.01 || h < 0.01 || w > 1.0 || h > 1.0 {
        return None;
    }
    if x + w > 1.0001 || y + h > 1.0001 {
        return None;
    }
    Some(CropRoi { x, y, w, h })
}

#[derive(Clone)]
struct RotateCache {
    by_index: HashMap<u32, bool>,
    active: Option<(u32, bool)>,
    crop_roi: Option<CropRoi>,
}

static ROTATE_CACHE: OnceLock<Mutex<Option<RotateCache>>> = OnceLock::new();

fn rotate_cache() -> &'static Mutex<Option<RotateCache>> {
    ROTATE_CACHE.get_or_init(|| Mutex::new(None))
}

pub(crate) fn invalidate_rotate_cache() {
    *lock(rotate_cache()) = None;
}

/// A boolean in `byIndex` wins; missing means follow top-level `rotate180` if active, else false.
#[cfg(test)]
fn stored_rotate180(camera: &Value, index: u32) -> bool {
    let Some(camera) = camera.as_object() else {
        return false;
    };
    if let Some(by_index) = camera.get("byIndex").and_then(Value::as_object)
        && let Some(record) = by_index.get(&index.to_string())
    {
        return record
            .get("rotate180")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }
    let active = camera
        .get("index")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok());
    if active == Some(index) {
        return camera
            .get("rotate180")
            .and_then(Value::as_bool)
            .unwrap_or(false);
    }
    false
}

fn load_camera_cache() -> Option<RotateCache> {
    let root = local_config::project_root().ok()?;
    let config = local_config::load_document(&root).ok()?;
    let crop_roi = config.get("cropRoi").and_then(parse_crop_roi);
    let mut by_index_map = HashMap::new();
    let mut active = None;
    if let Some(camera) = config.get("camera") {
        if let Some(by_index) = camera.get("byIndex").and_then(Value::as_object) {
            for (key, record) in by_index {
                if let Ok(cam_idx) = key.parse::<u32>() {
                    let flag = record
                        .get("rotate180")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    by_index_map.insert(cam_idx, flag);
                }
            }
        }
        active = camera
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .map(|active_idx| {
                let flag = camera
                    .get("rotate180")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                (active_idx, flag)
            });
    }
    let cache = RotateCache {
        by_index: by_index_map,
        active,
        crop_roi,
    };
    *lock(rotate_cache()) = Some(cache.clone());
    Some(cache)
}

fn rotate_180_for(index: u32) -> bool {
    {
        let guard = lock(rotate_cache());
        if let Some(cache) = guard.as_ref() {
            if let Some(&flag) = cache.by_index.get(&index) {
                return flag;
            }
            if let Some((active_idx, flag)) = cache.active
                && active_idx == index
            {
                return flag;
            }
            return false;
        }
    }
    let Some(cache) = load_camera_cache() else {
        return false;
    };
    if let Some(&flag) = cache.by_index.get(&index) {
        return flag;
    }
    if let Some((active_idx, flag)) = cache.active
        && active_idx == index
    {
        return flag;
    }
    false
}

fn crop_roi_active() -> Option<CropRoi> {
    {
        let guard = lock(rotate_cache());
        if let Some(cache) = guard.as_ref() {
            return cache.crop_roi;
        }
    }
    load_camera_cache().and_then(|cache| cache.crop_roi)
}

/// Write `exposureAbsolute` and `gain` onto this camera's `byIndex` record and driver settings.
fn write_exposure_gain(
    config: &mut Value,
    index: u32,
    exposure_absolute: i32,
    gain: f32,
    is_pylon: bool,
) -> Result<(), String> {
    let Some(root) = config.as_object_mut() else {
        return Err("Config must be a JSON object.".to_string());
    };
    if root.get("camera").is_some_and(|camera| !camera.is_object()) {
        return Err("Camera settings must be a JSON object.".to_string());
    }
    let camera = root
        .entry("camera")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| "Camera settings must be a JSON object.".to_string())?;
    let active = camera
        .get("index")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value <= 32);
    let copied = if active == Some(index) {
        [
            "resolution",
            "displayFps",
            "focus",
            "brightness",
            "contrast",
            "scale",
            "rotate180",
        ]
        .into_iter()
        .filter_map(|name| camera.get(name).map(|value| (name, value.clone())))
        .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let replace_by_index = match camera.get("byIndex") {
        Some(value) if value.is_null() => true,
        Some(value) if !value.is_object() => {
            return Err("Camera byIndex must be a JSON object.".to_string());
        }
        _ => false,
    };
    if replace_by_index {
        camera.insert("byIndex".to_string(), json!({}));
    }
    let gain_json = json_gain(gain);
    {
        let by_index = camera
            .entry("byIndex")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("byIndex is an object");
        let key = index.to_string();
        let entry = match by_index.get_mut(&key) {
            Some(record) if record.is_object() => record.as_object_mut().expect("record object"),
            _ => {
                let mut record = serde_json::Map::new();
                for (name, value) in copied {
                    record.insert(name.to_string(), value);
                }
                by_index.insert(key.clone(), Value::Object(record));
                by_index
                    .get_mut(&key)
                    .and_then(Value::as_object_mut)
                    .expect("inserted record object")
            }
        };
        entry.insert("exposureAbsolute".to_string(), json!(exposure_absolute));
        entry.insert("gain".to_string(), gain_json.clone());
    }
    if is_pylon {
        let _ = uvc_object_mut(camera);
        let pylon = camera
            .entry("pylonSettings")
            .or_insert_with(default_pylon_value);
        if !pylon.is_object() {
            *pylon = default_pylon_value();
        }
        let pylon = pylon.as_object_mut().expect("pylon settings");
        let exposure_us = exposure_config_to_us(&ExposureConfig {
            auto: false,
            absolute: exposure_absolute,
        }) as f32;
        pylon.insert("exposureTimeUs".to_string(), json!(exposure_us));
        pylon.insert("gainDb".to_string(), json!(gain.clamp(0.0, 48.0)));
    } else {
        let uvc = uvc_object_mut(camera);
        uvc.insert("autoExposure".to_string(), json!(false));
        uvc.insert("exposureAbsolute".to_string(), json!(exposure_absolute));
        uvc.insert("gain".to_string(), gain_json);
    }
    Ok(())
}

fn remember_exposure_gain(
    index: u32,
    exposure_absolute: i32,
    gain: f32,
    is_pylon: bool,
) -> Result<(), String> {
    let root = local_config::project_root()?;
    let mut config = local_config::load_document(&root)?;
    write_exposure_gain(&mut config, index, exposure_absolute, gain, is_pylon)?;
    local_config::save_document(&root, &config)
}

fn remember_pylon_exposure_gain(exposure_us: f32, gain_db: f32) -> Result<(), String> {
    remember_pylon(|settings| {
        settings.insert("exposureTimeUs".to_string(), json!(exposure_us));
        settings.insert("gainDb".to_string(), json!(gain_db));
    })
}

/// A number in `byIndex` wins. Null, or no record, means leave autofocus.
fn stored_focus(camera: &Value, index: u32) -> Option<u32> {
    let camera = camera.as_object()?;
    if let Some(by_index) = camera.get("byIndex").and_then(Value::as_object)
        && let Some(record) = by_index.get(&index.to_string())
    {
        return record.get("focus").and_then(focus_number);
    }
    let active = camera
        .get("index")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())?;
    if active == index {
        return camera.get("focus").and_then(focus_number);
    }
    None
}

fn focus_number(value: &Value) -> Option<u32> {
    let number = value
        .as_u64()
        .or_else(|| value.as_i64().and_then(|number| u64::try_from(number).ok()))?;
    let number = u32::try_from(number).ok()?;
    (number <= 100).then_some(number)
}

fn stored_focus_for(index: u32) -> Option<u32> {
    let root = local_config::project_root().ok()?;
    let config = local_config::load_document(&root).ok()?;
    stored_focus(config.get("camera")?, index)
}

fn remember_focus(index: u32, focus: Option<u32>) -> Result<(), String> {
    let root = local_config::project_root()?;
    let mut config = local_config::load_document(&root)?;
    write_focus(&mut config, index, focus)?;
    local_config::save_document(&root, &config)
}

/// Write only `focus`, on this camera's record and on the active camera.
/// `None` clears a saved manual value so the camera stays on autofocus.
fn write_focus(config: &mut Value, index: u32, focus: Option<u32>) -> Result<(), String> {
    let Some(root) = config.as_object_mut() else {
        return Err("Config must be a JSON object.".to_string());
    };
    if root.get("camera").is_some_and(|camera| !camera.is_object()) {
        return Err("Camera settings must be a JSON object.".to_string());
    }
    let camera = root.entry("camera").or_insert_with(|| json!({}));
    let Some(camera) = camera.as_object_mut() else {
        return Err("Camera settings must be a JSON object.".to_string());
    };
    let stored = match focus {
        Some(value) => json!(value),
        None => Value::Null,
    };
    let active = camera
        .get("index")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| *value <= 32);
    let copied = if active == Some(index) {
        [
            "resolution",
            "displayFps",
            "brightness",
            "contrast",
            "scale",
            "rotate180",
            "exposureAbsolute",
            "gain",
        ]
        .into_iter()
        .filter_map(|name| camera.get(name).map(|value| (name, value.clone())))
        .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let replace_by_index = match camera.get("byIndex") {
        Some(value) if value.is_null() => true,
        Some(value) if !value.is_object() => {
            return Err("Camera byIndex must be a JSON object.".to_string());
        }
        _ => false,
    };
    if replace_by_index {
        camera.insert("byIndex".to_string(), json!({}));
    }
    {
        let by_index = camera
            .entry("byIndex")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("byIndex is an object");
        let key = index.to_string();
        match by_index.get_mut(&key) {
            Some(record) if record.is_object() => {
                record
                    .as_object_mut()
                    .expect("focus record")
                    .insert("focus".to_string(), stored.clone());
            }
            _ => {
                let mut record = serde_json::Map::new();
                for (name, value) in copied {
                    record.insert(name.to_string(), value);
                }
                record.insert("focus".to_string(), stored.clone());
                by_index.insert(key, Value::Object(record));
            }
        }
    }
    if active == Some(index) {
        camera.insert("focus".to_string(), stored);
    }
    touch_uvc_focus(camera, focus);
    Ok(())
}

fn parse_resolution(text: &str) -> Option<Requested> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (size, rate) = match text.split_once('@') {
        Some((size, rate)) => (size, Some(rate)),
        None => (text, None),
    };
    let (width, height) = size.split_once('x')?;
    let width = width.parse::<u32>().ok()?;
    let height = height.parse::<u32>().ok()?;
    if width == 0 || height == 0 {
        return None;
    }
    let fps_milli = match rate {
        Some(rate) => Some(parse_fps_milli(rate)?),
        None => None,
    };
    Some(Requested {
        width,
        height,
        fps_milli,
    })
}

fn parse_fps_milli(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (whole, frac) = match text.split_once('.') {
        Some((whole, frac)) => (whole, Some(frac)),
        None => (text, None),
    };
    let whole = whole.parse::<u32>().ok()?;
    let Some(frac) = frac else {
        return whole.checked_mul(1000);
    };
    if frac.is_empty() || frac.len() > 3 || !frac.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let digits = frac.parse::<u32>().ok()?;
    let scale = 10_u32.pow(3 - frac.len() as u32);
    whole
        .checked_mul(1000)?
        .checked_add(digits.checked_mul(scale)?)
}

fn is_resource(message: &str) -> bool {
    message.contains("0xC00D3704")
        || message
            .to_ascii_lowercase()
            .contains("lack of hardware resources")
}

fn short_camera(text: &str) -> String {
    let text = text.trim();
    if text.is_empty() {
        return "Camera did not open.".to_string();
    }
    let mut end = text.len();
    if let Some(index) = text.find('\n') {
        end = end.min(index);
    }
    let text = text[..end].trim();
    if text.chars().count() > 180 {
        let cut = text
            .char_indices()
            .nth(180)
            .map(|(index, _)| index)
            .unwrap_or(text.len());
        format!("Camera did not open. {}…", text[..cut].trim_end())
    } else {
        format!("Camera did not open. {text}")
    }
}

fn round_fps(fps: f32) -> f32 {
    (fps * 10.0).round() / 10.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PixelFormat {
    Mjpeg,
    Nv12,
    Yuy2,
    Rgb24,
    Rgb8,
}

impl PixelFormat {
    fn label(self) -> &'static str {
        match self {
            Self::Mjpeg => "MJPEG",
            Self::Nv12 => "NV12",
            Self::Yuy2 => "YUY2",
            Self::Rgb24 => "RGB24",
            Self::Rgb8 => "RGB8",
        }
    }

    /// NV12 is the layout these cameras stream without a second transform.
    fn preference(self) -> u8 {
        match self {
            Self::Nv12 => 3,
            Self::Mjpeg => 2,
            Self::Yuy2 => 1,
            Self::Rgb24 | Self::Rgb8 => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mode {
    index: u32,
    width: u32,
    height: u32,
    fps_num: u32,
    fps_den: u32,
    format: PixelFormat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Requested {
    width: u32,
    height: u32,
    /// Thousandths of a frame. Absent means the rate closest to 30 fps.
    fps_milli: Option<u32>,
}

/// Pick a mode the camera actually listed.
///
/// A saved size and rate win when that size is listed. Otherwise the highest
/// 16:9 mode at 30 fps wins, or the closest listed rate when 30 is absent.
/// NV12 wins ties. 640×480 is used only when it is the saved mode, or when
/// the camera lists nothing else.
fn choose_mode(modes: &[Mode], wanted: Option<Requested>) -> Option<Mode> {
    let usable: Vec<&Mode> = modes
        .iter()
        .filter(|mode| mode.width > 0 && mode.height > 0 && mode.fps_num > 0 && mode.fps_den > 0)
        .collect();
    if usable.is_empty() {
        return None;
    }
    if let Some(wanted) = wanted {
        let same_size: Vec<&Mode> = usable
            .iter()
            .copied()
            .filter(|mode| mode.width == wanted.width && mode.height == wanted.height)
            .collect();
        if !same_size.is_empty() {
            return Some(pick_sized(&same_size, wanted.fps_milli.unwrap_or(30_000)));
        }
    }
    Some(default_mode(&usable))
}

fn pick_sized(modes: &[&Mode], target_milli: u32) -> Mode {
    modes
        .iter()
        .copied()
        .max_by_key(|mode| {
            let distance = fps_milli(mode).abs_diff(u64::from(target_milli));
            (
                u64::MAX - distance,
                mode.format.preference(),
                u32::MAX - mode.index,
            )
        })
        .copied()
        .expect("sized mode list is not empty")
}

fn default_mode(modes: &[&Mode]) -> Mode {
    let sixteen: Vec<&Mode> = modes
        .iter()
        .copied()
        .filter(|mode| is_sixteen_by_nine(mode))
        .collect();
    let pool: &[&Mode] = if sixteen.is_empty() { modes } else { &sixteen };
    let nearest = pool
        .iter()
        .map(|mode| fps_milli(mode).abs_diff(30_000))
        .min()
        .unwrap_or(0);
    pool.iter()
        .copied()
        .filter(|mode| fps_milli(mode).abs_diff(30_000) == nearest)
        .max_by_key(|mode| {
            (
                mode.width as u64 * mode.height as u64,
                mode.format.preference(),
                u32::MAX - mode.index,
            )
        })
        .copied()
        .expect("default mode list is not empty")
}

fn is_sixteen_by_nine(mode: &Mode) -> bool {
    mode.width.saturating_mul(9) == mode.height.saturating_mul(16)
}

fn mode_id(mode: Mode) -> String {
    format!(
        "{}x{}@{}",
        mode.width,
        mode.height,
        fps_token(fps_milli(&mode))
    )
}

fn fps_token(milli: u64) -> String {
    let whole = milli / 1000;
    let frac = milli % 1000;
    if frac == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{frac:03}")
            .trim_end_matches('0')
            .to_string()
    }
}

/// One entry per size and rate. NV12 represents that entry when it is listed.
fn mode_choices(modes: &[Mode]) -> Vec<Mode> {
    let mut choices: Vec<Mode> = Vec::new();
    for mode in modes {
        if mode.width == 0 || mode.height == 0 || mode.fps_num == 0 || mode.fps_den == 0 {
            continue;
        }
        let rate = fps_milli(mode);
        if let Some(existing) = choices.iter_mut().find(|item| {
            item.width == mode.width && item.height == mode.height && fps_milli(item) == rate
        }) {
            if mode.format.preference() > existing.format.preference() {
                *existing = *mode;
            }
        } else {
            choices.push(*mode);
        }
    }
    choices.sort_by(|left, right| {
        let area = (right.width as u64 * right.height as u64)
            .cmp(&(left.width as u64 * left.height as u64));
        area.then(fps_milli(right).cmp(&fps_milli(left)))
    });
    choices
}

fn fps_milli(mode: &Mode) -> u64 {
    (mode.fps_num as u64).saturating_mul(1000) / mode.fps_den as u64
}

struct FpsMeter {
    stamps: VecDeque<Instant>,
}

impl FpsMeter {
    fn new() -> Self {
        Self {
            stamps: VecDeque::new(),
        }
    }

    fn note(&mut self, now: Instant) {
        self.stamps.push_back(now);
        let window = Duration::from_secs(1);
        while self
            .stamps
            .front()
            .is_some_and(|stamp| now.saturating_duration_since(*stamp) > window)
        {
            self.stamps.pop_front();
        }
    }

    fn measured(&self, now: Instant) -> Option<f32> {
        let window = Duration::from_secs(1);
        let recent: Vec<Instant> = self
            .stamps
            .iter()
            .copied()
            .filter(|stamp| now.saturating_duration_since(*stamp) <= window)
            .collect();
        if recent.len() < 2 {
            return None;
        }
        let span = recent
            .last()
            .unwrap()
            .saturating_duration_since(*recent.first().unwrap());
        if span < Duration::from_millis(200) {
            return None;
        }
        Some((recent.len() - 1) as f32 / span.as_secs_f32())
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}


#[cfg(windows)]
#[path = "session_windows.rs"]
mod session;

#[cfg(not(windows))]
#[path = "session_stub.rs"]
mod session;

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(
        index: u32,
        width: u32,
        height: u32,
        fps_num: u32,
        fps_den: u32,
        format: PixelFormat,
    ) -> Mode {
        Mode {
            index,
            width,
            height,
            fps_num,
            fps_den,
            format,
        }
    }

    #[test]
    fn snapshot_copies_the_still_and_leaves_the_preview_slot() {
        let mut slots = FrameSlots {
            preview: None,
            still: None,
        };
        assert!(slots.copy_still().is_none());
        assert!(slots.take_preview().is_none());
        slots.publish(FrameHandle::owned(vec![1, 2, 3]));
        let still = slots.copy_still().expect("still");
        let preview = slots.take_preview().expect("preview");
        assert!(still.same_as(&preview));
        still
            .with_pixels(|bytes| assert_eq!(bytes, &[1, 2, 3]))
            .unwrap();
        preview
            .with_pixels(|bytes| assert_eq!(bytes, &[1, 2, 3]))
            .unwrap();
        assert!(slots.take_preview().is_none());
        let again = slots.copy_still().expect("still remains");
        assert!(again.same_as(&still));
        slots.publish(FrameHandle::owned(vec![4]));
        let new_still = slots.copy_still().expect("new still");
        assert!(!new_still.same_as(&still));
        new_still
            .with_pixels(|bytes| assert_eq!(bytes, &[4]))
            .unwrap();
        slots
            .take_preview()
            .expect("new preview")
            .with_pixels(|bytes| assert_eq!(bytes, &[4]))
            .unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn media_buffer_is_handed_off_without_a_second_copy() {
        session::startup().expect("media foundation");
        let mut slots = FrameSlots {
            preview: None,
            still: None,
        };
        slots.publish(session::memory_frame(&[9, 8, 7]).expect("buffer"));
        let still = slots.copy_still().expect("still");
        let preview = slots.take_preview().expect("preview");
        assert!(still.same_as(&preview));
        still
            .with_pixels(|bytes| assert_eq!(bytes, &[9, 8, 7]))
            .unwrap();
        slots.publish(session::memory_frame(&[4]).expect("next buffer"));
        still
            .with_pixels(|bytes| assert_eq!(bytes, &[9, 8, 7]))
            .unwrap();
        slots
            .copy_still()
            .expect("new still")
            .with_pixels(|bytes| assert_eq!(bytes, &[4]))
            .unwrap();
    }

    #[test]
    fn focus_maps_the_slider_onto_the_device_range() {
        assert_eq!(focus_device_value(0, 0, 255, 1), 0);
        assert_eq!(focus_device_value(100, 0, 255, 1), 255);
        assert_eq!(focus_device_value(50, 0, 255, 1), 127);
        assert_eq!(focus_device_value(100, 0, 10, 3), 9);
        assert_eq!(focus_device_value(0, 10, 20, 5), 10);
        assert_eq!(focus_device_value(100, 10, 20, 5), 20);
        assert_eq!(focus_device_value(50, 10, 20, 5), 15);
        assert_eq!(focus_device_value(1, 0, 100, 5), 0);
        assert_eq!(focus_device_value(5, 0, 100, 5), 5);
        assert_eq!(focus_device_value(100, 5, 5, 1), 5);
        assert_eq!(focus_device_value(40, 0, 100, 0), 40);
        assert_eq!(focus_device_value(40, 0, 100, -2), 40);
        assert_eq!(focus_device_value(80, 20, 10, 1), 20);
        assert_eq!(focus_device_value(200, 0, 100, 1), 100);
    }

    #[test]
    fn stored_focus_ignores_null_and_prefers_the_camera_record() {
        let camera = json!({
            "index": 0,
            "focus": 20,
            "byIndex": {
                "0": { "focus": null, "resolution": "640x480@30" },
                "1": { "focus": 80 }
            }
        });
        assert_eq!(stored_focus(&camera, 0), None);
        assert_eq!(stored_focus(&camera, 1), Some(80));
        assert_eq!(stored_focus(&camera, 2), None);
        let active = json!({ "index": 1, "focus": 40 });
        assert_eq!(stored_focus(&active, 1), Some(40));
        assert_eq!(stored_focus(&active, 0), None);
    }

    #[test]
    fn write_focus_changes_only_the_focus_fields() {
        let mut config = json!({
            "trainingDir": "D:\\shots",
            "camera": {
                "index": 1,
                "resolution": "1920x1080@30",
                "displayFps": 15,
                "focus": null,
                "brightness": 60,
                "contrast": 40,
                "byIndex": {
                    "1": {
                        "resolution": "1920x1080@30",
                        "displayFps": 15,
                        "focus": null,
                        "brightness": 60,
                        "contrast": 40,
                        "scale": { "mmPerPx": 0.25, "width": 1280, "height": 720 }
                    }
                }
            }
        });
        write_focus(&mut config, 1, Some(35)).unwrap();
        assert_eq!(config["trainingDir"], "D:\\shots");
        assert_eq!(config["camera"]["resolution"], "1920x1080@30");
        assert_eq!(config["camera"]["displayFps"], 15);
        assert_eq!(config["camera"]["brightness"], 60);
        assert_eq!(config["camera"]["contrast"], 40);
        assert_eq!(config["camera"]["focus"], 35);
        assert_eq!(config["camera"]["byIndex"]["1"]["focus"], 35);
        assert_eq!(config["camera"]["byIndex"]["1"]["brightness"], 60);
        assert_eq!(config["camera"]["byIndex"]["1"]["scale"]["mmPerPx"], 0.25);
        assert_eq!(config["camera"]["byIndex"]["1"]["scale"]["width"], 1280);
        assert_eq!(
            config["camera"]["byIndex"]["1"]["resolution"],
            "1920x1080@30"
        );

        let mut bare = json!({
            "camera": {
                "index": 0,
                "resolution": "1280x720@30",
                "displayFps": 20,
                "focus": null,
                "brightness": 50,
                "contrast": 50
            }
        });
        write_focus(&mut bare, 0, Some(70)).unwrap();
        assert_eq!(bare["camera"]["focus"], 70);
        assert_eq!(bare["camera"]["resolution"], "1280x720@30");
        assert_eq!(bare["camera"]["brightness"], 50);
        assert_eq!(bare["camera"]["byIndex"]["0"]["focus"], 70);
        assert_eq!(bare["camera"]["byIndex"]["0"]["resolution"], "1280x720@30");
        assert_eq!(bare["camera"]["byIndex"]["0"]["displayFps"], 20);
        assert_eq!(bare["camera"]["byIndex"]["0"]["contrast"], 50);

        write_focus(&mut bare, 2, Some(10)).unwrap();
        assert_eq!(bare["camera"]["focus"], 70);
        assert_eq!(bare["camera"]["byIndex"]["2"]["focus"], 10);
        assert!(bare["camera"]["byIndex"]["2"].get("resolution").is_none());

        write_focus(&mut config, 1, None).unwrap();
        assert!(config["camera"]["focus"].is_null());
        assert!(config["camera"]["byIndex"]["1"]["focus"].is_null());
        assert_eq!(config["camera"]["byIndex"]["1"]["scale"]["mmPerPx"], 0.25);
        assert_eq!(config["camera"]["brightness"], 60);
        assert_eq!(config["camera"]["resolution"], "1920x1080@30");
        assert_eq!(config["trainingDir"], "D:\\shots");

        let mut scaled = json!({
            "camera": {
                "index": 0,
                "resolution": "1280x720@30",
                "displayFps": 15,
                "scale": { "mmPerPx": 0.5, "width": 1000, "height": 800 }
            }
        });
        write_focus(&mut scaled, 0, Some(12)).unwrap();
        assert_eq!(scaled["camera"]["focus"], 12);
        assert_eq!(scaled["camera"]["scale"]["mmPerPx"], 0.5);
        assert_eq!(scaled["camera"]["byIndex"]["0"]["scale"]["mmPerPx"], 0.5);
        assert_eq!(scaled["camera"]["byIndex"]["0"]["scale"]["width"], 1000);
        assert_eq!(
            scaled["camera"]["byIndex"]["0"]["resolution"],
            "1280x720@30"
        );

        let mut cleared = json!({
            "camera": {
                "index": 0,
                "byIndex": null,
                "resolution": "640x480@30"
            }
        });
        write_focus(&mut cleared, 0, Some(8)).unwrap();
        assert_eq!(cleared["camera"]["byIndex"]["0"]["focus"], 8);
        assert_eq!(
            cleared["camera"]["byIndex"]["0"]["resolution"],
            "640x480@30"
        );

        let mut blocked = json!({
            "detectRois": [null, null, null, null],
            "camera": { "index": 0, "byIndex": ["not-an-object"] }
        });
        let before = blocked.clone();
        let err = write_focus(&mut blocked, 0, Some(1)).unwrap_err();
        assert!(err.contains("byIndex"), "{err}");
        assert_eq!(blocked, before);
    }

    #[test]
    fn blank_request_skips_640x480_when_a_higher_mode_is_listed() {
        let modes = vec![
            mode(0, 640, 480, 60, 1, PixelFormat::Mjpeg),
            mode(1, 1280, 720, 30, 1, PixelFormat::Yuy2),
            mode(2, 1920, 1080, 30, 1, PixelFormat::Mjpeg),
        ];
        let chosen = choose_mode(&modes, None).unwrap();
        assert_eq!(
            (chosen.width, chosen.height, chosen.format),
            (1920, 1080, PixelFormat::Mjpeg)
        );
    }

    #[test]
    fn slow_high_resolution_loses_to_a_smooth_lower_one() {
        let modes = vec![
            mode(0, 3840, 2160, 5, 1, PixelFormat::Mjpeg),
            mode(1, 1920, 1080, 30000, 1001, PixelFormat::Nv12),
            mode(2, 640, 480, 120, 1, PixelFormat::Yuy2),
        ];
        let chosen = choose_mode(&modes, None).unwrap();
        assert_eq!((chosen.width, chosen.height), (1920, 1080));
        assert_eq!(chosen.fps_num, 30000);
    }

    #[test]
    fn saved_resolution_is_used_when_it_is_listed() {
        let modes = vec![
            mode(0, 640, 480, 30, 1, PixelFormat::Mjpeg),
            mode(1, 1920, 1080, 30, 1, PixelFormat::Mjpeg),
            mode(2, 1280, 720, 60, 1, PixelFormat::Yuy2),
            mode(3, 1280, 720, 30, 1, PixelFormat::Mjpeg),
        ];
        let chosen = choose_mode(
            &modes,
            Some(Requested {
                width: 1280,
                height: 720,
                fps_milli: None,
            }),
        )
        .unwrap();
        assert_eq!(
            (chosen.width, chosen.height, chosen.format),
            (1280, 720, PixelFormat::Mjpeg)
        );
        assert_eq!(chosen.fps_num, 30);
    }

    #[test]
    fn missing_saved_resolution_uses_the_highest_smooth_mode() {
        let modes = vec![
            mode(0, 640, 480, 30, 1, PixelFormat::Yuy2),
            mode(1, 1920, 1080, 30, 1, PixelFormat::Nv12),
        ];
        let chosen = choose_mode(
            &modes,
            Some(Requested {
                width: 3840,
                height: 2160,
                fps_milli: Some(30_000),
            }),
        )
        .unwrap();
        assert_eq!(
            (chosen.width, chosen.height, chosen.format),
            (1920, 1080, PixelFormat::Nv12)
        );
    }

    #[test]
    fn default_is_the_highest_16_by_9_at_30_and_prefers_nv12() {
        let modes = vec![
            mode(0, 640, 480, 30, 1, PixelFormat::Nv12),
            mode(1, 1920, 1440, 30, 1, PixelFormat::Nv12),
            mode(2, 2560, 1440, 15, 1, PixelFormat::Nv12),
            mode(3, 1920, 1080, 30, 1, PixelFormat::Mjpeg),
            mode(4, 1920, 1080, 30, 1, PixelFormat::Nv12),
            mode(5, 1280, 720, 30, 1, PixelFormat::Nv12),
        ];
        let chosen = choose_mode(&modes, None).unwrap();
        assert_eq!(
            (chosen.width, chosen.height, chosen.format),
            (1920, 1080, PixelFormat::Nv12)
        );
    }

    #[test]
    fn exact_saved_rate_is_not_replaced_by_a_higher_mode() {
        let modes = vec![
            mode(0, 2560, 1440, 30, 1, PixelFormat::Nv12),
            mode(1, 1280, 720, 30, 1, PixelFormat::Mjpeg),
            mode(2, 1280, 720, 30, 1, PixelFormat::Nv12),
        ];
        let chosen = choose_mode(
            &modes,
            Some(Requested {
                width: 1280,
                height: 720,
                fps_milli: Some(30_000),
            }),
        )
        .unwrap();
        assert_eq!(
            (chosen.width, chosen.height, chosen.format),
            (1280, 720, PixelFormat::Nv12)
        );
        assert_eq!(mode_id(chosen), "1280x720@30");
    }

    #[test]
    fn missing_saved_mode_does_not_fall_back_to_vga() {
        let modes = vec![
            mode(0, 640, 480, 120, 1, PixelFormat::Nv12),
            mode(1, 1280, 720, 30, 1, PixelFormat::Nv12),
        ];
        let chosen = choose_mode(
            &modes,
            Some(Requested {
                width: 3840,
                height: 2160,
                fps_milli: Some(30_000),
            }),
        )
        .unwrap();
        assert_eq!((chosen.width, chosen.height), (1280, 720));
    }

    #[test]
    fn nv12_block_becomes_rgb() {
        let rgb = nv12_to_rgb(&[16, 16, 16, 16, 128, 128], 2, 2).unwrap();
        assert_eq!(rgb.len(), 12);
    }

    #[test]
    fn nv12_block_becomes_a_jpeg() {
        let jpeg = encode_frame(
            &[16, 16, 16, 16, 128, 128],
            Mode {
                index: 0,
                width: 2,
                height: 2,
                fps_num: 30,
                fps_den: 1,
                format: PixelFormat::Nv12,
            },
        )
        .unwrap();
        assert!(jpeg.starts_with(&[0xFF, 0xD8]), "{jpeg:?}");
    }

    #[test]
    fn preview_fits_large_modes_inside_720p() {
        assert_eq!(preview_size(3840, 2160), (1280, 720));
        assert_eq!(preview_size(2560, 1440), (1280, 720));
        assert_eq!(preview_size(1920, 1080), (1280, 720));
        assert_eq!(preview_size(1920, 1440), (960, 720));
        assert_eq!(preview_size(1440, 1080), (960, 720));
        assert_eq!(preview_size(1280, 720), (1280, 720));
        assert_eq!(preview_size(640, 480), (640, 480));
        assert_eq!(preview_size(640, 360), (640, 360));
    }

    #[test]
    fn scaled_nv12_keeps_the_sampled_pixel() {
        let mut bytes = vec![1, 2, 3, 4, 5, 6, 7, 8];
        bytes.extend_from_slice(&[10, 20, 30, 40]);
        let scaled = scale_nv12(&bytes, 4, 2, 2, 2).unwrap();
        assert_eq!(scaled, vec![1, 3, 5, 7, 10, 20]);
    }

    #[test]
    fn preview_encode_shrinks_a_tall_nv12_frame() {
        let width = 8_u32;
        let height = 722_u32;
        let y_size = (width * height) as usize;
        let bytes = vec![16_u8; y_size + y_size / 2];
        let (jpeg, preview_width, preview_height) = encode_preview(
            &bytes,
            Mode {
                index: 0,
                width,
                height,
                fps_num: 30,
                fps_den: 1,
                format: PixelFormat::Nv12,
            },
        )
        .unwrap();
        assert_eq!((preview_width, preview_height), (6, 720));
        assert!(jpeg.starts_with(&[0xFF, 0xD8]), "{jpeg:?}");
        assert!(jpeg.len() < bytes.len());
    }

    #[test]
    fn only_listed_vga_stays_vga() {
        let modes = vec![mode(0, 640, 480, 30, 1, PixelFormat::Mjpeg)];
        let chosen = choose_mode(&modes, None).unwrap();
        assert_eq!((chosen.width, chosen.height), (640, 480));
    }

    #[test]
    fn measured_fps_uses_the_frames_inside_one_second() {
        let start = Instant::now();
        let mut meter = FpsMeter::new();
        for step in 0..10 {
            meter.note(start + Duration::from_millis(step * 100));
        }
        let fps = meter.measured(start + Duration::from_millis(900)).unwrap();
        assert!((fps - 10.0).abs() < 0.2, "{fps}");
        assert!(
            meter
                .measured(start + Duration::from_millis(2500))
                .is_none()
        );
    }

    #[test]
    fn yuy2_pair_becomes_two_pixels() {
        let rgb = yuy2_to_rgb(&[128, 128, 128, 128], 2, 1).unwrap();
        assert_eq!(rgb.len(), 6);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens a real camera"]
    fn live_preview_is_smaller_than_the_capture() {
        let listed = list_cameras().expect("list cameras");
        if listed.is_empty() {
            eprintln!("no cameras enumerated");
            return;
        }
        for index in listed {
            let _ = capture_still(Some(index)).expect("open");
            thread::sleep(Duration::from_millis(400));
            let started = Instant::now();
            let body = capture_preview(Some(index), None, None).expect("preview");
            eprintln!(
                "camera {index} preview encode {} ms capture {}x{} preview {}x{} fps={} jpeg_chars={}",
                started.elapsed().as_millis(),
                body["width"],
                body["height"],
                body["previewWidth"],
                body["previewHeight"],
                body["fps"],
                body["image"].as_str().map(|image| image.len()).unwrap_or(0)
            );
            let width = body["width"].as_u64().unwrap_or(0);
            let height = body["height"].as_u64().unwrap_or(0);
            let preview_width = body["previewWidth"].as_u64().unwrap_or(0);
            let preview_height = body["previewHeight"].as_u64().unwrap_or(0);
            assert!(preview_width > 0 && preview_width <= 1280, "{body}");
            assert!(preview_height > 0 && preview_height <= 720, "{body}");
            assert!(preview_width <= width && preview_height <= height, "{body}");
            let fps = body["fps"].as_f64().unwrap_or(0.0);
            assert!(fps > 20.0, "camera {index} capture fps {fps}: {body}");
            for step in 0..3 {
                thread::sleep(Duration::from_millis(66));
                let body = capture_preview(Some(index), None, None).expect("preview");
                let fps = body["fps"].as_f64().unwrap_or(0.0);
                eprintln!(
                    "camera {index} preview step {step} fps={fps} {}x{}",
                    body["previewWidth"], body["previewHeight"]
                );
                assert!(fps > 20.0, "camera {index} capture fps {fps}");
                assert!(body["previewWidth"].as_u64().unwrap_or(9999) <= 1280);
                assert!(body["previewHeight"].as_u64().unwrap_or(9999) <= 720);
            }
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens a real camera"]
    fn live_sustained_rate() {
        let listed = list_cameras().expect("list cameras");
        if listed.is_empty() {
            eprintln!("no cameras enumerated");
            return;
        }
        for index in listed {
            let modes = list_camera_modes(Some(index)).expect("modes");
            eprintln!("camera {index} modes {}", modes["default"]);
            let _ = capture_still(Some(index)).expect("open");
            for step in 0..4 {
                thread::sleep(Duration::from_millis(500));
                let started = Instant::now();
                let body = capture_still(Some(index)).expect("frame");
                eprintln!(
                    "camera {index} step {step}: convert {} ms, {}x{} timestamp={}",
                    started.elapsed().as_millis(),
                    body["width"],
                    body["height"],
                    body["timestamp_ms"]
                );
                assert_eq!(body["status"], "pass", "{body}");
                assert!(body["width"].as_u64().unwrap_or(0) > 0, "{body}");
                assert!(body["height"].as_u64().unwrap_or(0) > 0, "{body}");
                assert!(body["timestamp_ms"].as_u64().unwrap_or(0) > 0, "{body}");
            }
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens a real camera"]
    fn live_cameras_open_one_at_a_time() {
        let listed = list_cameras().expect("list cameras");
        if listed.is_empty() {
            eprintln!("no cameras enumerated");
            return;
        }
        session::startup().expect("media foundation");
        for index in &listed {
            match session::explain(*index) {
                Ok(text) => eprintln!("{text}"),
                Err(err) => eprintln!("explain {index}: {err}"),
            }
        }
        // Open the later index first so a front camera is not only tried
        // after the other device has been streaming.
        let mut order = listed.clone();
        order.reverse();
        let mut opened = Vec::new();
        for index in &order {
            match capture_still(Some(*index)) {
                Ok(body) if body["status"] == "pass" => {
                    thread::sleep(Duration::from_millis(800));
                    let again = capture_still(Some(*index)).expect("second frame");
                    eprintln!(
                        "camera {index}: {}x{} timestamp={}",
                        again["width"], again["height"], again["timestamp_ms"]
                    );
                    assert_eq!(again["status"], "pass", "{again}");
                    assert!(again["width"].as_u64().unwrap_or(0) > 0, "{again}");
                    assert!(again["height"].as_u64().unwrap_or(0) > 0, "{again}");
                    opened.push(*index);
                }
                Ok(body) => eprintln!("camera {index} failed: {body}"),
                Err(err) => eprintln!("camera {index} error: {err}"),
            }
        }
        assert_eq!(
            opened.len(),
            listed.len(),
            "every camera should stream: listed {listed:?}, opened {opened:?}"
        );
        if opened.len() >= 2 {
            let back = capture_still(Some(opened[0])).expect("reopen");
            eprintln!(
                "reopen camera {}: {}x{} timestamp={}",
                opened[0], back["width"], back["height"], back["timestamp_ms"]
            );
            assert_eq!(back["status"], "pass", "reopen after switch: {back}");
            thread::sleep(Duration::from_millis(800));
            let again = capture_still(Some(opened[0])).expect("reopen frame");
            assert_eq!(again["status"], "pass", "{again}");
            assert!(again["width"].as_u64().unwrap_or(0) > 0, "{again}");
        }
    }

    #[test]
    fn driver_block_follows_camera_type() {
        let uvc = load_camera_driver(&json!({ "index": 1 }));
        assert_eq!(uvc.kind, CameraDriverKind::Uvc);
        assert_eq!(uvc.device_index, 1);
        assert!(!uvc.uvc.auto_exposure);
        assert_eq!(uvc.uvc.exposure_absolute, 156);
        assert!(!uvc.uvc.auto_focus);
        assert_eq!(uvc.uvc.focus_absolute, 25);
        assert!(!uvc.uvc.auto_white_balance);
        assert_eq!(uvc.uvc.white_balance_kelvin, 4500);
        assert_eq!(uvc.uvc.gain, 0.0);
        assert_eq!(uvc.pylon.pixel_format, "RGB8");
        assert!((uvc.pylon.exposure_time_us - 15000.0).abs() < f32::EPSILON);

        let open = uvc_controls_for_open(&uvc, Some(50)).unwrap();
        assert_eq!(open.focus_absolute, 50);
        assert!(!open.auto_focus);
        assert_eq!(open.exposure_absolute, 156);

        let partial = load_camera_driver(&json!({
            "deviceIndex": 3,
            "uvcSettings": { "gain": 2 }
        }));
        assert_eq!(partial.device_index, 3);
        assert_eq!(partial.uvc.gain, 2.0);
        assert_eq!(partial.uvc.exposure_absolute, 156);

        let indexed = load_camera_driver(&json!({ "index": 1, "deviceIndex": 0 }));
        assert_eq!(indexed.device_index, 1);

        let pylon = load_camera_driver(&json!({
            "type": "pylon",
            "deviceIndex": 4,
            "pylonSettings": {
                "exposureTimeUs": 15000.0,
                "gainDb": 0.0,
                "pixelFormat": "RGB8"
            }
        }));
        assert_eq!(pylon.kind, CameraDriverKind::Pylon);
        assert!(uvc_controls_for_open(&pylon, None).is_none());
        let mut backend = open_backend(&pylon);
        let missing = backend.capture_frame().unwrap_err();
        assert!(
            missing.as_str().contains("Pylon") || missing.as_str().contains("Basler"),
            "unexpected capture error: {missing}"
        );
        let exposure = ExposureConfig {
            auto: false,
            absolute: 156,
        };
        let exp_err = backend.set_exposure(&exposure).unwrap_err();
        assert!(
            exp_err.as_str().contains("Pylon") || exp_err.as_str().contains("Basler"),
            "unexpected exposure error: {exp_err}"
        );
        let gain_err = backend.set_gain(0.0).unwrap_err();
        assert!(
            gain_err.as_str().contains("Pylon") || gain_err.as_str().contains("Basler"),
            "unexpected gain error: {gain_err}"
        );
        assert!(backend.set_focus(false, Some(25)).is_ok());
        assert!(backend.set_white_balance(false, Some(4500)).is_ok());
    }

    #[test]
    fn pylon_buffer_converts_supported_formats_to_rgb() {
        // RGB8 with row stride padding
        let rgb8 = vec![10, 20, 30, 40, 50, 60, 99, 99, 1, 2, 3, 4, 5, 6, 88, 88];
        let converted = pylon_buffer_to_rgb(&rgb8, 2, 2, 8, "RGB8").unwrap();
        assert_eq!(converted, vec![10, 20, 30, 40, 50, 60, 1, 2, 3, 4, 5, 6]);

        // BGR8 swaps R and B
        let bgr8 = vec![30, 20, 10, 60, 50, 40];
        assert_eq!(
            pylon_buffer_to_rgb(&bgr8, 2, 1, 6, "BGR8").unwrap(),
            vec![10, 20, 30, 40, 50, 60]
        );

        // Mono8 expands grayscale to R=G=B
        let mono = vec![12, 240];
        assert_eq!(
            pylon_buffer_to_rgb(&mono, 2, 1, 2, "Mono8").unwrap(),
            vec![12, 12, 12, 240, 240, 240]
        );

        // BayerRG8 demosaics cleanly without panicking on 2x2
        let bayer = vec![200, 100, 100, 50];
        let debayered = pylon_buffer_to_rgb(&bayer, 2, 2, 2, "BayerRG8").unwrap();
        assert_eq!(debayered.len(), 12);
        assert_eq!(debayered[0], 200);
        assert_eq!(debayered[11], 50);

        assert!(pylon_buffer_to_rgb(&rgb8, 2, 2, 6, "YUV422Packed").is_err());
    }

    #[test]
    fn rgb8_frame_encodes_and_scales_for_preview() {
        let width = 1920_u32;
        let height = 1080_u32;
        let bytes = vec![128_u8; (width * height * 3) as usize];
        let mode = Mode {
            index: 0,
            width,
            height,
            fps_num: 30_000,
            fps_den: 1000,
            format: PixelFormat::Rgb8,
        };
        let (rgb, w, h) = rgb_frame(&bytes, mode).unwrap();
        assert_eq!((w, h), (1920, 1080));
        assert_eq!(rgb.len(), bytes.len());

        let (jpeg, pw, ph) = encode_preview(&bytes, mode).unwrap();
        assert_eq!((pw, ph), (1280, 720));
        assert!(jpeg.starts_with(&[0xFF, 0xD8]));
    }

    #[test]
    fn pylon_settings_parse_serial_and_clamp_ranges() {
        let parsed = read_pylon_settings(Some(&json!({
            "exposureTimeUs": 25000.0,
            "gainDb": 6.5,
            "pixelFormat": "BayerRG8",
            "serial": " 40123456 "
        })));
        assert!((parsed.exposure_time_us - 25000.0).abs() < f32::EPSILON);
        assert!((parsed.gain_db - 6.5).abs() < f32::EPSILON);
        assert_eq!(parsed.pixel_format, "BayerRG8");
        assert_eq!(parsed.serial.as_deref(), Some("40123456"));

        let fallback = read_pylon_settings(Some(&json!({
            "exposureTimeUs": -10.0,
            "gainDb": 99.0,
            "pixelFormat": "",
            "serial": "   "
        })));
        assert!((fallback.exposure_time_us - 15000.0).abs() < f32::EPSILON);
        assert!((fallback.gain_db - 0.0).abs() < f32::EPSILON);
        assert_eq!(fallback.pixel_format, "RGB8");
        assert!(fallback.serial.is_none());
    }

    #[test]
    fn clamped_control_logs_the_applied_value() {
        assert_eq!(control_note("exposure", 156, 156), "exposure 156");
        assert_eq!(
            control_note("exposure", 156, -6),
            "exposure 156 applied as -6"
        );
        assert_eq!(control_note("focus", 25, 63), "focus 25 applied as 63");
    }

    #[test]
    fn exposure_uses_absolute_units_or_log2_seconds() {
        assert_eq!(exposure_device_value(156, 1, 5000, 1), 156);
        assert_eq!(exposure_device_value(156, -13, -1, 1), -6);
        assert_eq!(gain_device_value(0.0, 0, 255, 1), 0);
        assert_eq!(snap_control_value(12, 0, 100, 5), 10);
        assert_eq!(
            white_balance_device_value(4500, 2800, 6500, 10).unwrap(),
            4500
        );
        assert!(white_balance_device_value(4500, 0, 255, 1).is_err());
    }

    #[test]
    fn manual_focus_writes_the_uvc_absolute_value() {
        let mut config = json!({
            "camera": {
                "index": 1,
                "focus": null,
                "brightness": 60,
                "uvcSettings": {
                    "exposureAbsolute": 156,
                    "autoFocus": true,
                    "focusAbsolute": 10,
                    "gain": 0
                }
            }
        });
        write_focus(&mut config, 1, Some(25)).unwrap();
        assert_eq!(config["camera"]["focus"], 25);
        assert_eq!(config["camera"]["byIndex"]["1"]["focus"], 25);
        assert_eq!(config["camera"]["uvcSettings"]["focusAbsolute"], 25);
        assert_eq!(config["camera"]["uvcSettings"]["autoFocus"], false);
        assert_eq!(config["camera"]["uvcSettings"]["exposureAbsolute"], 156);
        assert_eq!(config["camera"]["uvcSettings"]["gain"], 0);
        assert_eq!(config["camera"]["brightness"], 60);
        write_focus(&mut config, 1, None).unwrap();
        assert!(config["camera"]["focus"].is_null());
        assert_eq!(config["camera"]["uvcSettings"]["autoFocus"], true);
        assert_eq!(config["camera"]["uvcSettings"]["focusAbsolute"], 25);
        assert_eq!(config["camera"]["pylonSettings"]["pixelFormat"], "RGB8");
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "opens a real camera"]
    fn live_uvc_controls_preview_and_snapshot() {
        let index = saved_index();
        let exposure = set_camera_exposure(Some(index), 156, None).expect("exposure command");
        eprintln!("exposure {exposure}");
        assert_eq!(exposure["status"], "pass", "{exposure}");
        let applied = exposure["applied"].as_i64().expect("applied exposure");
        assert!(
            applied == 156 || (-13..=-1).contains(&applied),
            "{exposure}"
        );

        let gain = set_camera_gain(Some(index), 0.0, None).expect("gain command");
        eprintln!("gain {gain}");
        assert_eq!(gain["status"], "pass", "{gain}");
        assert_eq!(gain["applied"].as_i64().unwrap_or(-1), 0, "{gain}");

        let focus = set_camera_focus(Some(index), 25, None).expect("focus command");
        eprintln!("focus {focus}");
        assert_eq!(focus["status"], "pass", "{focus}");
        assert_eq!(focus["focus"], 25);

        let preview = capture_preview(Some(index), None, None).expect("preview");
        assert_eq!(preview["status"], "pass", "{preview}");
        let image = preview["image"].as_str().unwrap_or("");
        assert!(image.starts_with("data:image/jpeg"), "{preview}");

        let still = capture_still(Some(index)).expect("snapshot");
        assert_eq!(still["status"], "pass", "{still}");
        assert!(still["width"].as_u64().unwrap_or(0) > 0, "{still}");
        assert!(still["height"].as_u64().unwrap_or(0) > 0, "{still}");

        let again = capture_preview(Some(index), None, None).expect("preview continues");
        assert_eq!(again["status"], "pass", "{again}");
        assert!(
            again["image"]
                .as_str()
                .unwrap_or("")
                .starts_with("data:image/jpeg"),
            "{again}"
        );
    }

    #[test]
    fn full_res_preview_keeps_native_dimensions() {
        let width = 1920_u32;
        let height = 1080_u32;
        let rgb_bytes = vec![128_u8; (width * height * 3) as usize];
        let rgb_mode = Mode {
            index: 0,
            width,
            height,
            fps_num: 30_000,
            fps_den: 1000,
            format: PixelFormat::Rgb8,
        };
        let (jpeg, fw, fh) = encode_full_preview(&rgb_bytes, rgb_mode).unwrap();
        assert_eq!((fw, fh), (1920, 1080));
        assert!(jpeg.starts_with(&[0xFF, 0xD8]));

        let nv12_size = (width * height * 3 / 2) as usize;
        let nv12_bytes = vec![64_u8; nv12_size];
        let nv12_mode = Mode {
            index: 0,
            width,
            height,
            fps_num: 30_000,
            fps_den: 1000,
            format: PixelFormat::Nv12,
        };
        let (nv12_jpeg, nfw, nfh) = encode_full_preview(&nv12_bytes, nv12_mode).unwrap();
        assert_eq!((nfw, nfh), (1920, 1080));
        assert!(nv12_jpeg.starts_with(&[0xFF, 0xD8]));
    }

    #[test]
    fn rgb_preview_frame_scales_1080p_and_keeps_vga() {
        let nv12_1080 = vec![64_u8; (1920 * 1080 * 3 / 2) as usize];
        let mode_1080 = Mode {
            index: 0,
            width: 1920,
            height: 1080,
            fps_num: 30_000,
            fps_den: 1000,
            format: PixelFormat::Nv12,
        };
        let (rgb, rw, rh) = rgb_preview_frame(&nv12_1080, mode_1080).unwrap();
        assert_eq!((rw, rh), (1280, 720));
        assert_eq!(rgb.len(), 1280 * 720 * 3);

        let rgb_vga = vec![90_u8; 640 * 480 * 3];
        let mode_vga = Mode {
            index: 0,
            width: 640,
            height: 480,
            fps_num: 30_000,
            fps_den: 1000,
            format: PixelFormat::Rgb8,
        };
        let (vga, vw, vh) = rgb_preview_frame(&rgb_vga, mode_vga).unwrap();
        assert_eq!((vw, vh), (640, 480));
        assert_eq!(vga.len(), 640 * 480 * 3);
    }

    #[test]
    fn rotate_rgb_180_and_nv12_180_invert_pixel_order() {
        // 2x2 RGB pixels: top-left (1,2,3), top-right (4,5,6), bottom-left (7,8,9), bottom-right (10,11,12)
        let original = vec![1_u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
        let mut rotated = original.clone();
        rotate_rgb_180(&mut rotated);
        assert_eq!(rotated, vec![10, 11, 12, 7, 8, 9, 4, 5, 6, 1, 2, 3]);
        rotate_rgb_180(&mut rotated);
        assert_eq!(rotated, original);

        // 4x2 NV12: 8 Y bytes followed by 2 UV pairs (4 bytes)
        let nv12 = vec![10_u8, 20, 30, 40, 50, 60, 70, 80, 1, 2, 3, 4];
        let nv12_rot = rotate_nv12_180(&nv12, 4, 2).unwrap();
        assert_eq!(nv12_rot, vec![80, 70, 60, 50, 40, 30, 20, 10, 3, 4, 1, 2]);
        let nv12_back = rotate_nv12_180(&nv12_rot, 4, 2).unwrap();
        assert_eq!(nv12_back, nv12);

        let rgb_mode = Mode {
            index: 0,
            width: 2,
            height: 2,
            fps_num: 30_000,
            fps_den: 1000,
            format: PixelFormat::Rgb8,
        };
        let (jpeg, pw, ph) = encode_preview_oriented(&original, rgb_mode, true).unwrap();
        assert_eq!((pw, ph), (2, 2));
        assert!(jpeg.starts_with(&[0xFF, 0xD8]));
        let (full_jpeg, fw, fh) = encode_full_preview_oriented(&nv12, Mode {
            index: 0,
            width: 4,
            height: 2,
            fps_num: 30_000,
            fps_den: 1000,
            format: PixelFormat::Nv12,
        }, true).unwrap();
        assert_eq!((fw, fh), (4, 2));
        assert!(full_jpeg.starts_with(&[0xFF, 0xD8]));
    }

    #[test]
    fn stored_rotate180_prefers_by_index_and_defaults_false() {
        let camera = json!({
            "index": 1,
            "rotate180": true,
            "byIndex": {
                "0": { "rotate180": true },
                "1": { "rotate180": false }
            }
        });
        assert!(stored_rotate180(&camera, 0));
        assert!(!stored_rotate180(&camera, 1));
        assert!(!stored_rotate180(&camera, 2));

        let legacy = json!({ "index": 2, "rotate180": true });
        assert!(stored_rotate180(&legacy, 2));
        assert!(!stored_rotate180(&legacy, 0));
    }

    #[test]
    fn write_exposure_gain_updates_camera_and_driver_settings() {
        let mut config = json!({
            "camera": {
                "index": 0,
                "byIndex": {
                    "0": {
                        "focus": 42,
                        "rotate180": true,
                        "scale": { "mmPerPx": 0.1, "width": 1280, "height": 720 }
                    }
                }
            }
        });
        write_exposure_gain(&mut config, 0, -5, 12.0, false).unwrap();
        assert_eq!(config["camera"]["byIndex"]["0"]["exposureAbsolute"], -5);
        assert_eq!(config["camera"]["byIndex"]["0"]["gain"], 12);
        assert_eq!(config["camera"]["byIndex"]["0"]["focus"], 42);
        assert_eq!(config["camera"]["byIndex"]["0"]["rotate180"], true);
        assert_eq!(config["camera"]["uvcSettings"]["autoExposure"], false);
        assert_eq!(config["camera"]["uvcSettings"]["exposureAbsolute"], -5);
        assert_eq!(config["camera"]["uvcSettings"]["gain"], 12);

        let driver = load_camera_driver(&config["camera"]);
        assert_eq!(driver.uvc.exposure_absolute, -5);
        assert_eq!(driver.uvc.gain, 12.0);
        assert!(!driver.uvc.auto_exposure);

        write_exposure_gain(&mut config, 1, 200, 6.5, true).unwrap();
        assert_eq!(config["camera"]["byIndex"]["1"]["exposureAbsolute"], 200);
        assert_eq!(config["camera"]["byIndex"]["1"]["gain"], 6.5);
        assert_eq!(config["camera"]["pylonSettings"]["gainDb"], 6.5);
    }

    #[test]
    fn parse_crop_roi_validates_and_rejects_invalid_values() {
        let valid = json!({ "x": 0.1, "y": 0.2, "w": 0.5, "h": 0.6 });
        let parsed = parse_crop_roi(&valid).expect("valid cropRoi");
        assert!((parsed.x - 0.1).abs() < 1e-9);
        assert!((parsed.y - 0.2).abs() < 1e-9);
        assert!((parsed.w - 0.5).abs() < 1e-9);
        assert!((parsed.h - 0.6).abs() < 1e-9);

        assert!(parse_crop_roi(&Value::Null).is_none());
        assert!(parse_crop_roi(&json!({ "x": -0.1, "y": 0.0, "w": 0.5, "h": 0.5 })).is_none());
        assert!(parse_crop_roi(&json!({ "x": 0.0, "y": 0.0, "w": 0.005, "h": 0.5 })).is_none());
        assert!(parse_crop_roi(&json!({ "x": 0.6, "y": 0.0, "w": 0.5, "h": 0.5 })).is_none());
        assert!(parse_crop_roi(&json!({ "x": 0.0, "y": 0.6, "w": 0.5, "h": 0.5 })).is_none());
    }

    #[test]
    fn crop_rgb_extracts_exact_subregion_and_clamps_bounds() {
        // 4x4 RGB image where pixel (x, y) is [x, y, x + y]
        let mut rgb = Vec::with_capacity(4 * 4 * 3);
        for y in 0..4u8 {
            for x in 0..4u8 {
                rgb.extend_from_slice(&[x, y, x + y]);
            }
        }
        let roi = CropRoi {
            x: 0.25,
            y: 0.5,
            w: 0.5,
            h: 0.5,
        };
        let (cropped, cw, ch) = crop_rgb(&rgb, 4, 4, roi).unwrap();
        assert_eq!((cw, ch), (2, 2));
        // Expected pixels: (1,2), (2,2), (1,3), (2,3)
        assert_eq!(
            cropped,
            vec![1, 2, 3, 2, 2, 4, 1, 3, 4, 2, 3, 5]
        );

        let tiny = CropRoi {
            x: 0.99,
            y: 0.99,
            w: 0.01,
            h: 0.01,
        };
        let (clamped, tw, th) = crop_rgb(&rgb, 4, 4, tiny).unwrap();
        assert_eq!((tw, th), (1, 1));
        assert_eq!(clamped, vec![3, 3, 6]);
    }

    #[test]
    fn encode_preview_cropped_rotates_before_cropping() {
        // 4x4 RGB image: top-left 2x2 green, bottom-right 2x2 magenta, rest black.
        let mut rgb = vec![0_u8; 4 * 4 * 3];
        for y in 0..2 {
            for x in 0..2 {
                let idx = (y * 4 + x) * 3;
                rgb[idx] = 0;
                rgb[idx + 1] = 255;
                rgb[idx + 2] = 0;
            }
        }
        for y in 2..4 {
            for x in 2..4 {
                let idx = (y * 4 + x) * 3;
                rgb[idx] = 255;
                rgb[idx + 1] = 0;
                rgb[idx + 2] = 255;
            }
        }
        let mode = Mode {
            index: 0,
            width: 4,
            height: 4,
            fps_num: 30_000,
            fps_den: 1000,
            format: PixelFormat::Rgb8,
        };
        let roi = CropRoi {
            x: 0.0,
            y: 0.0,
            w: 0.5,
            h: 0.5,
        };
        let (jpeg, pw, ph, fw, fh) = encode_preview_cropped(&rgb, mode, true, Some(roi)).unwrap();
        assert_eq!((pw, ph, fw, fh), (2, 2, 2, 2));
        assert!(jpeg.starts_with(&[0xFF, 0xD8]));

        let (full_jpeg, fpw, fph, ffw, ffh) =
            encode_full_preview_cropped(&rgb, mode, true, Some(roi)).unwrap();
        assert_eq!((fpw, fph, ffw, ffh), (2, 2, 2, 2));
        assert!(full_jpeg.starts_with(&[0xFF, 0xD8]));

        // Rotated 180° puts bottom-right magenta 2x2 at top-left, untouched by 4:2:0 subsampling.
        let decoded = turbojpeg::decompress(&full_jpeg, turbojpeg::PixelFormat::RGB).unwrap();
        assert!(decoded.pixels[0] > 200 && decoded.pixels[1] < 50 && decoded.pixels[2] > 200);
    }
}
