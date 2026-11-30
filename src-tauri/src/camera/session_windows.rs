use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Media::DirectShow::{
    CameraControl_Exposure, CameraControl_Flags_Auto, CameraControl_Flags_Manual,
    CameraControl_Focus, IAMCameraControl, IAMVideoProcAmp, VideoProcAmp_Flags_Auto,
    VideoProcAmp_Flags_Manual, VideoProcAmp_Gain, VideoProcAmp_WhiteBalance,
};
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaBuffer, IMFMediaSource, IMFMediaType, IMFSample,
    IMFSourceReader, IMFSourceReaderCallback, IMFSourceReaderCallback_Impl, MF_API_VERSION,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_E_HW_MFT_FAILED_START_STREAMING, MF_E_NO_MORE_TYPES, MF_MT_FRAME_RATE,
    MF_MT_FRAME_RATE_RANGE_MAX, MF_MT_FRAME_RATE_RANGE_MIN, MF_MT_FRAME_SIZE, MF_MT_SUBTYPE,
    MF_READWRITE_DISABLE_CONVERTERS, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ASYNC_CALLBACK,
    MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MFCreateAttributes,
    MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFSTARTUP_NOSOCKET, MFShutdown,
    MFStartup, MFVideoFormat_MJPG, MFVideoFormat_NV12, MFVideoFormat_RGB24, MFVideoFormat_YUY2,
};
#[cfg(test)]
use windows::Win32::Media::MediaFoundation::{
    MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_E_INVALIDSTREAMNUMBER,
};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::core::{Error, HRESULT, Interface, Ref, implement};

use super::{
    FpsMeter, Mode, PixelFormat, RELEASE_WAIT, RESOURCE_CODE, Requested, UvcSettings,
    choose_mode, exposure_device_value, fps_milli, gain_device_value, lock, short_camera,
    snap_control_value, white_balance_device_value,
};

const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const ALL_STREAMS: u32 = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
const FLAG_ERROR: u32 = MF_SOURCE_READERF_ERROR.0 as u32;
const FLAG_EOS: u32 = MF_SOURCE_READERF_ENDOFSTREAM.0 as u32;
const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024;

struct Shared {
    stop: AtomicBool,
    flush_done: AtomicBool,
    reader: Mutex<Option<IMFSourceReader>>,
    slots: Mutex<super::FrameSlots>,
    frame_cv: Condvar,
    fps: Mutex<FpsMeter>,
    error: Mutex<Option<String>>,
}

impl Shared {
    fn new() -> Self {
        Self {
            stop: AtomicBool::new(false),
            flush_done: AtomicBool::new(false),
            reader: Mutex::new(None),
            slots: Mutex::new(super::FrameSlots {
                preview: None,
                still: None,
            }),
            frame_cv: Condvar::new(),
            fps: Mutex::new(FpsMeter::new()),
            error: Mutex::new(None),
        }
    }

    /// Replace both handles. The next sample overwrites them, so a slow
    /// preview cannot build a queue behind the reader. The still handle
    /// stays when the preview handle is taken. A buffer handed off here
    /// is dropped when the next sample replaces it, unless a command
    /// still holds that handle for encode.
    fn publish(&self, frame: super::FrameHandle) {
        if self.stop.load(Ordering::Acquire) {
            return;
        }
        {
            let mut slots = lock(&self.slots);
            if self.stop.load(Ordering::Acquire) {
                return;
            }
            slots.publish(frame);
        }
        lock(&self.fps).note(Instant::now());
        *lock(&self.error) = None;
        self.frame_cv.notify_all();
    }

    fn fail(&self, message: String) {
        *lock(&self.error) = Some(message);
        self.frame_cv.notify_all();
    }

    fn rearm(&self) {
        if self.stop.load(Ordering::Acquire) {
            return;
        }
        let reader = lock(&self.reader).clone();
        if let Some(reader) = reader {
            unsafe {
                let _ = reader.ReadSample(STREAM, 0, None, None, None, None);
            }
        }
    }
}

#[implement(IMFSourceReaderCallback)]
struct ReaderCallback {
    shared: Arc<Shared>,
}

impl IMFSourceReaderCallback_Impl for ReaderCallback_Impl {
    fn OnReadSample(
        &self,
        status: HRESULT,
        _stream: u32,
        flags: u32,
        _timestamp: i64,
        sample: Ref<IMFSample>,
    ) -> windows::core::Result<()> {
        if self.shared.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        if status.is_err() {
            self.shared.fail(short_camera(&hresult_text(status)));
            return Ok(());
        }
        if flags & (FLAG_ERROR | FLAG_EOS) != 0 {
            self.shared
                .fail(short_camera("The camera stopped streaming."));
            return Ok(());
        }
        // Request the next sample before keeping this buffer so the
        // driver is not stalled on the snapshot encode. The pixels stay
        // in the media buffer. Encoding locks it later, on the command
        // thread.
        self.shared.rearm();
        if self.shared.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        if let Some(sample) = sample.as_ref()
            && let Some(frame) = media_frame(sample)
        {
            self.shared.publish(super::FrameHandle::media(frame));
        }
        Ok(())
    }

    fn OnFlush(&self, _stream: u32) -> windows::core::Result<()> {
        self.shared.flush_done.store(true, Ordering::Release);
        self.shared.frame_cv.notify_all();
        Ok(())
    }

    fn OnEvent(
        &self,
        _stream: u32,
        _event: Ref<windows::Win32::Media::MediaFoundation::IMFMediaEvent>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

struct FocusRange {
    control: IAMCameraControl,
    min: i32,
    max: i32,
    step: i32,
    default_value: i32,
    caps: i32,
}

struct ControlSpan {
    min: i32,
    max: i32,
    step: i32,
    default_value: i32,
    caps: i32,
}

fn camera_control_range(
    control: &IAMCameraControl,
    property: i32,
    label: &str,
) -> Result<ControlSpan, String> {
    read_control_range(label, |min, max, step, default_value, caps| unsafe {
        control.GetRange(property, min, max, step, default_value, caps)
    })
}

fn proc_amp_range(
    control: &IAMVideoProcAmp,
    property: i32,
    label: &str,
) -> Result<ControlSpan, String> {
    read_control_range(label, |min, max, step, default_value, caps| unsafe {
        control.GetRange(property, min, max, step, default_value, caps)
    })
}

fn read_control_range(
    label: &str,
    read: impl FnOnce(*mut i32, *mut i32, *mut i32, *mut i32, *mut i32) -> windows::core::Result<()>,
) -> Result<ControlSpan, String> {
    let mut min = 0_i32;
    let mut max = 0_i32;
    let mut step = 0_i32;
    let mut default_value = 0_i32;
    let mut caps = 0_i32;
    read(&mut min, &mut max, &mut step, &mut default_value, &mut caps)
        .map_err(|err| short_camera(&mf_error(&err)))
        .map_err(|err| {
            if err == "Camera did not open." {
                format!("This camera does not support {label}.")
            } else {
                err
            }
        })?;
    Ok(ControlSpan {
        min,
        max,
        step,
        default_value,
        caps,
    })
}

fn write_camera_control(
    control: &IAMCameraControl,
    property: i32,
    value: i32,
    flags: i32,
    label: &str,
) -> Result<i32, String> {
    unsafe {
        control
            .Set(property, value, flags)
            .map_err(|err| format!("{label}: {}", short_camera(&mf_error(&err))))?;
        let mut got = value;
        let mut got_flags = flags;
        if control.Get(property, &mut got, &mut got_flags).is_ok() {
            return Ok(got);
        }
    }
    Ok(value)
}

fn write_proc_amp(
    control: &IAMVideoProcAmp,
    property: i32,
    value: i32,
    flags: i32,
    label: &str,
) -> Result<i32, String> {
    unsafe {
        control
            .Set(property, value, flags)
            .map_err(|err| format!("{label}: {}", short_camera(&mf_error(&err))))?;
        let mut got = value;
        let mut got_flags = flags;
        if control.Get(property, &mut got, &mut got_flags).is_ok() {
            return Ok(got);
        }
    }
    Ok(value)
}

pub(super) struct Device {
    index: u32,
    modes: Vec<Mode>,
    mode: Mode,
    shared: Arc<Shared>,
    reader: Option<IMFSourceReader>,
    source: Option<IMFMediaSource>,
    activate: Option<IMFActivate>,
    alive: bool,
}

impl Device {
    pub(super) fn index(&self) -> u32 {
        self.index
    }

    pub(super) fn modes(&self) -> Vec<Mode> {
        self.modes.clone()
    }

    /// The open reader already matches this request, so a settings change
    /// does not reopen the camera when the chosen mode is unchanged.
    pub(super) fn serves(&self, wanted: Option<Requested>) -> bool {
        self.alive && choose_mode(&self.modes, wanted).is_some_and(|mode| mode == self.mode)
    }

    pub(super) fn mode(&self) -> Mode {
        self.mode
    }

    pub(super) fn fps(&self) -> Option<f32> {
        lock(&self.shared.fps).measured(Instant::now())
    }

    pub(super) fn wait_frame(&self, timeout: Duration) -> Result<super::FrameHandle, String> {
        self.wait_slot(timeout, true)
    }

    /// Clone the still handle. This does not take the preview handle, so
    /// a snapshot does not make the paced preview wait for another sample.
    pub(super) fn copy_still(&self, timeout: Duration) -> Result<super::FrameHandle, String> {
        self.wait_slot(timeout, false)
    }

    /// Manual focus. `percent` is the 0–100 slider stored as `focusAbsolute`.
    /// The driver min, max, and step are queried and the slider is mapped
    /// onto that range, so the written value is inside the range and on a
    /// step. The returned value is the one the driver kept. A camera that
    /// cannot be cast, or whose range or set call fails, returns an error
    /// and leaves the open session running.
    pub(super) fn set_focus(&self, percent: u32) -> Result<i32, String> {
        let range = self.focus_range()?;
        let manual = CameraControl_Flags_Manual.0;
        if range.caps != 0 && range.caps & manual == 0 {
            return Err("This camera does not support manual focus.".to_string());
        }
        let value = super::focus_device_value(percent, range.min, range.max, range.step);
        unsafe {
            range
                .control
                .Set(CameraControl_Focus.0, value, manual)
                .map_err(|err| short_camera(&mf_error(&err)))?;
            let mut got = value;
            let mut got_flags = manual;
            if range
                .control
                .Get(CameraControl_Focus.0, &mut got, &mut got_flags)
                .is_ok()
            {
                return Ok(got);
            }
        }
        Ok(value)
    }

    /// Autofocus. The same failure leaves the open session running.
    pub(super) fn set_autofocus(&self) -> Result<(), String> {
        let range = self.focus_range()?;
        let auto = CameraControl_Flags_Auto.0;
        if range.caps != 0 && range.caps & auto == 0 {
            return Err("This camera does not support autofocus.".to_string());
        }
        unsafe {
            range
                .control
                .Set(CameraControl_Focus.0, range.default_value, auto)
                .map_err(|err| short_camera(&mf_error(&err)))?;
        }
        Ok(())
    }

    /// Push the UVC block onto this open reader. One rejected control
    /// does not undo the others. The caller keeps the stream either way.
    /// `phase` is only used in the log (`before capture` or `open`).
    pub(super) fn apply_uvc(&self, settings: &UvcSettings, phase: &str) -> Result<(), String> {
        let mut notes = Vec::new();
        let mut errors = Vec::new();
        if settings.auto_exposure {
            match self.set_exposure_control(true, settings.exposure_absolute) {
                Ok(_) => notes.push("exposure auto".to_string()),
                Err(err) => errors.push(err),
            }
        } else {
            match self.set_exposure_control(false, settings.exposure_absolute) {
                Ok(applied) => notes.push(super::control_note(
                    "exposure",
                    i64::from(settings.exposure_absolute),
                    applied,
                )),
                Err(err) => errors.push(err),
            }
        }
        if settings.auto_white_balance {
            match self.set_white_balance_control(true, settings.white_balance_kelvin) {
                Ok(_) => notes.push("white balance auto".to_string()),
                Err(err) => errors.push(err),
            }
        } else {
            match self.set_white_balance_control(false, settings.white_balance_kelvin) {
                Ok(applied) => notes.push(super::control_note(
                    "white balance",
                    i64::from(settings.white_balance_kelvin),
                    applied,
                )),
                Err(err) => errors.push(err),
            }
        }
        match self.set_gain_control(settings.gain) {
            Ok(applied) => {
                let requested = if settings.gain.is_finite() {
                    i64::from(settings.gain.round() as i32)
                } else {
                    i64::from(applied)
                };
                notes.push(super::control_note("gain", requested, applied));
            }
            Err(err) => errors.push(err),
        }
        if settings.auto_focus {
            match self.set_autofocus() {
                Ok(()) => notes.push("focus auto".to_string()),
                Err(err) => errors.push(err),
            }
        } else {
            match self.set_focus(settings.focus_absolute) {
                Ok(applied) => notes.push(super::control_note(
                    "focus",
                    i64::from(settings.focus_absolute),
                    applied,
                )),
                Err(err) => errors.push(err),
            }
        }
        if !notes.is_empty() {
            eprintln!("UVC controls ({phase}): {}", notes.join(", "));
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join(" "))
        }
    }

    pub(super) fn set_exposure_control(
        &self,
        auto: bool,
        absolute: i32,
    ) -> Result<i32, String> {
        self.set_named_camera_control(
            CameraControl_Exposure.0,
            "exposure",
            auto,
            absolute,
            true,
        )
    }

    pub(super) fn set_gain_control(&self, gain: f32) -> Result<i32, String> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| "Camera did not open.".to_string())?;
        let control = source
            .cast::<IAMVideoProcAmp>()
            .map_err(|_| "This camera does not support gain.".to_string())?;
        let range = proc_amp_range(&control, VideoProcAmp_Gain.0, "gain")?;
        let manual = VideoProcAmp_Flags_Manual.0;
        if range.caps != 0 && range.caps & manual == 0 {
            return Err("This camera does not support manual gain.".to_string());
        }
        let value = gain_device_value(gain, range.min, range.max, range.step);
        write_proc_amp(&control, VideoProcAmp_Gain.0, value, manual, "gain")
    }

    pub(super) fn set_white_balance_control(
        &self,
        auto: bool,
        kelvin: i32,
    ) -> Result<i32, String> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| "Camera did not open.".to_string())?;
        let control = source
            .cast::<IAMVideoProcAmp>()
            .map_err(|_| "This camera does not support white balance.".to_string())?;
        let range = proc_amp_range(&control, VideoProcAmp_WhiteBalance.0, "white balance")?;
        if auto {
            let flag = VideoProcAmp_Flags_Auto.0;
            if range.caps != 0 && range.caps & flag == 0 {
                return Err("This camera does not support automatic white balance.".to_string());
            }
            return write_proc_amp(
                &control,
                VideoProcAmp_WhiteBalance.0,
                range.default_value,
                flag,
                "white balance",
            );
        }
        let manual = VideoProcAmp_Flags_Manual.0;
        if range.caps != 0 && range.caps & manual == 0 {
            return Err("This camera does not support manual white balance.".to_string());
        }
        let value = white_balance_device_value(kelvin, range.min, range.max, range.step)?;
        write_proc_amp(
            &control,
            VideoProcAmp_WhiteBalance.0,
            value,
            manual,
            "white balance",
        )
    }

    fn set_named_camera_control(
        &self,
        property: i32,
        label: &str,
        auto: bool,
        absolute: i32,
        exposure: bool,
    ) -> Result<i32, String> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| "Camera did not open.".to_string())?;
        let control = source
            .cast::<IAMCameraControl>()
            .map_err(|_| format!("This camera does not support {label}."))?;
        let range = camera_control_range(&control, property, label)?;
        let flag = if auto {
            CameraControl_Flags_Auto.0
        } else {
            CameraControl_Flags_Manual.0
        };
        if range.caps != 0 && range.caps & flag == 0 {
            let mode = if auto { "automatic" } else { "manual" };
            return Err(format!("This camera does not support {mode} {label}."));
        }
        let value = if auto {
            range.default_value
        } else if exposure {
            exposure_device_value(absolute, range.min, range.max, range.step)
        } else {
            snap_control_value(absolute, range.min, range.max, range.step)
        };
        write_camera_control(&control, property, value, flag, label)
    }

    fn focus_range(&self) -> Result<FocusRange, String> {
        let source = self
            .source
            .as_ref()
            .ok_or_else(|| "Camera did not open.".to_string())?;
        let control = source
            .cast::<IAMCameraControl>()
            .map_err(|_| "This camera does not support focus.".to_string())?;
        let mut min = 0_i32;
        let mut max = 0_i32;
        let mut step = 0_i32;
        let mut default_value = 0_i32;
        let mut caps = 0_i32;
        unsafe {
            control
                .GetRange(
                    CameraControl_Focus.0,
                    &mut min,
                    &mut max,
                    &mut step,
                    &mut default_value,
                    &mut caps,
                )
                .map_err(|err| short_camera(&mf_error(&err)))?;
        }
        Ok(FocusRange {
            control,
            min,
            max,
            step,
            default_value,
            caps,
        })
    }

    fn wait_slot(
        &self,
        timeout: Duration,
        preview: bool,
    ) -> Result<super::FrameHandle, String> {
        let deadline = Instant::now() + timeout;
        let mut slots = lock(&self.shared.slots);
        loop {
            let ready = if preview {
                slots.take_preview()
            } else {
                slots.copy_still()
            };
            if let Some(bytes) = ready {
                return Ok(bytes);
            }
            if let Some(message) = lock(&self.shared.error).clone() {
                return Err(message);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err("Camera did not deliver a frame.".to_string());
            }
            let (next, wait) = self
                .shared
                .frame_cv
                .wait_timeout(slots, deadline.saturating_duration_since(now))
                .unwrap_or_else(|err| err.into_inner());
            slots = next;
            let empty = if preview {
                slots.preview.is_none()
            } else {
                slots.still.is_none()
            };
            if wait.timed_out() && empty {
                if let Some(message) = lock(&self.shared.error).clone() {
                    return Err(message);
                }
                return Err("Camera did not deliver a frame.".to_string());
            }
        }
    }

    /// Flush, then shut the media source down, then drop the reader.
    /// The hardware MFT stays reserved until `Shutdown` returns, so the
    /// next open waits before it activates another camera.
    pub(super) fn shutdown(&mut self) {
        if !self.alive {
            return;
        }
        self.alive = false;
        self.shared.stop.store(true, Ordering::SeqCst);
        {
            *lock(&self.shared.reader) = None;
        }
        // Flush while the reader still exists, wait until that flush
        // finishes, stop the source, then drop the reader. Shutting the
        // source down after the reader is gone leaves the hardware MFT
        // reserved, and the next open fails with 0xC00D3704.
        self.shared.flush_done.store(false, Ordering::Release);
        if let Some(reader) = self.reader.as_ref() {
            unsafe {
                let _ = reader.Flush(ALL_STREAMS);
            }
        }
        let started = Instant::now();
        while !self.shared.flush_done.load(Ordering::Acquire)
            && started.elapsed() < Duration::from_millis(500)
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        // Release the media buffers before the source shuts down.
        // A late callback sees `stop` and does not publish another one.
        lock(&self.shared.slots).clear();
        if let Some(source) = self.source.as_ref() {
            unsafe {
                let _ = source.Stop();
            }
        }
        self.reader.take();
        if let Some(source) = self.source.take() {
            unsafe {
                let _ = source.Shutdown();
            }
        }
        if let Some(activate) = self.activate.take() {
            unsafe {
                let _ = activate.ShutdownObject();
            }
        }
        std::thread::sleep(RELEASE_WAIT);
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub(super) fn startup() -> Result<(), String> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|err| short_camera(&mf_error(&err)))?;
        MFStartup(MF_API_VERSION, MFSTARTUP_NOSOCKET)
            .map_err(|err| short_camera(&mf_error(&err)))?;
    }
    Ok(())
}

pub(super) fn shutdown_platform() {
    unsafe {
        let _ = MFShutdown();
        CoUninitialize();
    }
}

pub(super) fn list_indexes() -> Result<Vec<u32>, String> {
    let devices = enum_devices()?;
    Ok((0..devices.count as u32).collect())
}

#[cfg(test)]
pub(super) fn explain(index: u32) -> Result<String, String> {
    let devices = enum_devices()?;
    let activate = devices
        .get(index)
        .ok_or_else(|| format!("Camera {index} was not found."))?;
    let name = friendly_name(&activate);
    drop(devices);
    let source = match unsafe { activate.ActivateObject::<IMFMediaSource>() } {
        Ok(source) => source,
        Err(err) => {
            release_failed(None, None, Some(activate));
            return Err(short_camera(&mf_error(&err)));
        }
    };
    let mut attributes = None;
    if let Err(err) = unsafe { MFCreateAttributes(&mut attributes, 2) } {
        release_failed(None, Some(source), Some(activate));
        return Err(short_camera(&mf_error(&err)));
    }
    let Some(attributes) = attributes else {
        release_failed(None, Some(source), Some(activate));
        return Err(short_camera("Could not list modes."));
    };
    if let Err(err) = unsafe {
        attributes
            .SetUINT32(&MF_READWRITE_DISABLE_CONVERTERS, 1)
            .and_then(|_| {
                attributes.SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 1)
            })
    } {
        release_failed(None, Some(source), Some(activate));
        return Err(short_camera(&mf_error(&err)));
    }
    let reader = match unsafe { MFCreateSourceReaderFromMediaSource(&source, &attributes) } {
        Ok(reader) => reader,
        Err(err) => {
            release_failed(None, Some(source), Some(activate));
            return Err(short_camera(&mf_error(&err)));
        }
    };
    let report = match stream_report(&reader) {
        Ok(report) => report,
        Err(message) => {
            release_failed(Some(reader), Some(source), Some(activate));
            return Err(message);
        }
    };
    release_failed(Some(reader), Some(source), Some(activate));
    Ok(format!("camera {index}: {name}\n{report}"))
}

#[cfg(test)]
fn friendly_name(activate: &IMFActivate) -> String {
    let mut value = windows::core::PWSTR::null();
    let mut length = 0_u32;
    let read = unsafe {
        activate.GetAllocatedString(
            &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
            &mut value,
            &mut length,
        )
    };
    if read.is_err() || value.0.is_null() {
        return String::new();
    }
    let name = unsafe {
        String::from_utf16_lossy(std::slice::from_raw_parts(value.0, length as usize))
    };
    unsafe { CoTaskMemFree(Some(value.0.cast())) };
    name
}

#[cfg(test)]
fn stream_report(reader: &IMFSourceReader) -> Result<String, String> {
    let mut lines = Vec::new();
    for stream in 0..8_u32 {
        match unsafe { reader.GetNativeMediaType(stream, 0) } {
            Ok(media_type) => {
                lines.push(format!("  stream {stream}: {}", mode_line(&media_type, 0)));
                let mut index = 1_u32;
                loop {
                    match unsafe { reader.GetNativeMediaType(stream, index) } {
                        Ok(media_type) => {
                            lines.push(format!("    {}", mode_line(&media_type, index)));
                            index = index.saturating_add(1);
                        }
                        Err(err) if err.code() == MF_E_NO_MORE_TYPES => break,
                        Err(_) => break,
                    }
                }
            }
            Err(err) if err.code() == MF_E_INVALIDSTREAMNUMBER => break,
            Err(err) if stream == 0 => return Err(short_camera(&mf_error(&err))),
            Err(_) => break,
        }
    }
    if lines.is_empty() {
        return Err(short_camera("Camera has no supported video mode."));
    }
    Ok(lines.join("\n"))
}

#[cfg(test)]
fn mode_line(media_type: &IMFMediaType, index: u32) -> String {
    let name = unsafe { media_type.GetGUID(&MF_MT_SUBTYPE) }
        .map(subtype_name)
        .unwrap_or_else(|_| "?".to_string());
    let (width, height) = unsafe { media_type.GetUINT64(&MF_MT_FRAME_SIZE) }
        .ok()
        .map(|size| ((size >> 32) as u32, size as u32))
        .unwrap_or((0, 0));
    let rate = best_rate(media_type)
        .map(|(numerator, denominator)| format!("{numerator}/{denominator}"))
        .unwrap_or_else(|| "?".to_string());
    format!("{index}: {width}x{height} {name} {rate}")
}

#[cfg(test)]
fn subtype_name(guid: windows::core::GUID) -> String {
    if guid == MFVideoFormat_MJPG {
        "MJPEG".to_string()
    } else if guid == MFVideoFormat_NV12 {
        "NV12".to_string()
    } else if guid == MFVideoFormat_YUY2 {
        "YUY2".to_string()
    } else if guid == MFVideoFormat_RGB24 {
        "RGB24".to_string()
    } else {
        format!("{guid:?}")
    }
}

pub(super) fn probe_modes(index: u32) -> Result<Vec<Mode>, String> {
    let devices = enum_devices()?;
    let activate = devices
        .get(index)
        .ok_or_else(|| format!("Camera {index} was not found."))?;
    drop(devices);
    let source = match unsafe { activate.ActivateObject::<IMFMediaSource>() } {
        Ok(source) => source,
        Err(err) => {
            release_failed(None, None, Some(activate));
            return Err(short_camera(&mf_error(&err)));
        }
    };
    let mut attributes = None;
    if let Err(err) = unsafe { MFCreateAttributes(&mut attributes, 2) } {
        release_failed(None, Some(source), Some(activate));
        return Err(short_camera(&mf_error(&err)));
    }
    let Some(attributes) = attributes else {
        release_failed(None, Some(source), Some(activate));
        return Err(short_camera("Could not list modes."));
    };
    if let Err(err) = unsafe {
        attributes
            .SetUINT32(&MF_READWRITE_DISABLE_CONVERTERS, 1)
            .and_then(|_| {
                attributes.SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 1)
            })
    } {
        release_failed(None, Some(source), Some(activate));
        return Err(short_camera(&mf_error(&err)));
    }
    let reader = match unsafe { MFCreateSourceReaderFromMediaSource(&source, &attributes) } {
        Ok(reader) => reader,
        Err(err) => {
            release_failed(None, Some(source), Some(activate));
            return Err(short_camera(&mf_error(&err)));
        }
    };
    let modes = match native_modes(&reader) {
        Ok(modes) => modes,
        Err(message) => {
            release_failed(Some(reader), Some(source), Some(activate));
            return Err(message);
        }
    };
    release_failed(Some(reader), Some(source), Some(activate));
    Ok(modes)
}

pub(super) fn open_device(index: u32, wanted: Option<Requested>) -> Result<Device, String> {
    // Leave extra hardware decoders off so they do not take the camera's
    // MFT slot. A failure with 0xC00D3704 shuts that source down and
    // retries once with hardware transforms on. The integrated camera
    // sometimes needs that second attempt. The async error arrives with
    // the first sample, so each attempt waits for a frame or that error.
    let mut last = "Camera did not open.".to_string();
    for hardware in [false, true] {
        match try_open(index, wanted, hardware) {
            Ok(mut device) => match confirm_started(&mut device) {
                Ok(()) => return Ok(device),
                Err(message) if super::is_resource(&message) => last = message,
                Err(message) => return Err(message),
            },
            Err(message) if super::is_resource(&message) => last = message,
            Err(message) => return Err(message),
        }
    }
    Err(last)
}

fn confirm_started(device: &mut Device) -> Result<(), String> {
    match device.copy_still(Duration::from_secs(2)) {
        Ok(_) => Ok(()),
        Err(message) if super::is_resource(&message) => {
            device.shutdown();
            Err(message)
        }
        Err(message) if message.contains("did not deliver a frame") => Ok(()),
        Err(message) => {
            device.shutdown();
            Err(message)
        }
    }
}

fn try_open(index: u32, wanted: Option<Requested>, hardware: bool) -> Result<Device, String> {
    let devices = enum_devices()?;
    let activate = devices
        .get(index)
        .ok_or_else(|| format!("Camera {index} was not found."))?;
    drop(devices);
    let source = unsafe { activate.ActivateObject::<IMFMediaSource>() }
        .map_err(|err| short_camera(&mf_error(&err)))?;
    let shared = Arc::new(Shared::new());
    let callback: IMFSourceReaderCallback = ReaderCallback {
        shared: Arc::clone(&shared),
    }
    .into();
    let attributes = match reader_attributes(&callback, hardware) {
        Ok(attributes) => attributes,
        Err(message) => {
            release_failed(None, Some(source), Some(activate));
            return Err(message);
        }
    };
    let reader = match unsafe { MFCreateSourceReaderFromMediaSource(&source, &attributes) } {
        Ok(reader) => reader,
        Err(err) => {
            release_failed(None, Some(source), Some(activate));
            return Err(short_camera(&mf_error(&err)));
        }
    };
    let mut device = Device {
        index,
        modes: Vec::new(),
        mode: Mode {
            index: 0,
            width: 0,
            height: 0,
            fps_num: 0,
            fps_den: 1,
            format: PixelFormat::Mjpeg,
        },
        shared: Arc::clone(&shared),
        reader: Some(reader),
        source: Some(source),
        activate: Some(activate),
        alive: true,
    };
    let reader = device.reader.as_ref().expect("reader");
    let modes = match native_modes(reader) {
        Ok(modes) => modes,
        Err(message) => {
            device.shutdown();
            return Err(message);
        }
    };
    device.modes = modes.clone();
    if let Err(message) = select_mode(reader, &modes, wanted, &mut device.mode) {
        device.shutdown();
        return Err(message);
    }
    // The source is open and the mode is selected, and ReadSample has not
    // started the callback. Write exposure, white balance, gain, and focus
    // on this handle now. A rejected control is a warning. Streaming still
    // starts, and this call does not run on the frame callback.
    super::apply_device_controls(&device, "before capture");
    *lock(&shared.reader) = device.reader.clone();
    let started = unsafe {
        device
            .reader
            .as_ref()
            .expect("reader")
            .ReadSample(STREAM, 0, None, None, None, None)
    };
    if let Err(err) = started {
        let message = short_camera(&mf_error(&err));
        device.shutdown();
        return Err(message);
    }
    Ok(device)
}

fn release_failed(
    reader: Option<IMFSourceReader>,
    source: Option<IMFMediaSource>,
    activate: Option<IMFActivate>,
) {
    if let Some(reader) = reader.as_ref() {
        unsafe {
            let _ = reader.Flush(ALL_STREAMS);
        }
    }
    if let Some(source) = source.as_ref() {
        unsafe {
            let _ = source.Stop();
        }
    }
    drop(reader);
    if let Some(source) = source {
        unsafe {
            let _ = source.Shutdown();
        }
    }
    if let Some(activate) = activate {
        unsafe {
            let _ = activate.ShutdownObject();
        }
    }
    std::thread::sleep(RELEASE_WAIT);
}

fn select_mode(
    reader: &IMFSourceReader,
    modes: &[Mode],
    wanted: Option<Requested>,
    chosen: &mut Mode,
) -> Result<(), String> {
    let mut remaining = modes.to_vec();
    let mut last = "Camera has no supported video mode.".to_string();
    while let Some(mode) = choose_mode(&remaining, wanted) {
        if let Some(wanted) = wanted {
            if mode.width != wanted.width || mode.height != wanted.height {
                break;
            }
            if let Some(target) = wanted.fps_milli
                && fps_milli(&mode).abs_diff(u64::from(target)) > 1_000
            {
                break;
            }
        }
        match set_native_mode(reader, mode) {
            Ok(()) => {
                *chosen = mode;
                return Ok(());
            }
            Err(err) if is_hresult_resource(&err) => {
                return Err(short_camera(&mf_error(&err)));
            }
            Err(err) => {
                last = mf_error(&err);
                remaining.retain(|item| item.index != mode.index);
            }
        }
    }
    Err(short_camera(&last))
}

fn set_native_mode(reader: &IMFSourceReader, mode: Mode) -> Result<(), Error> {
    let media_type = unsafe { reader.GetNativeMediaType(STREAM, mode.index) }?;
    unsafe {
        media_type.SetUINT64(&MF_MT_FRAME_RATE, pack_ratio(mode.fps_num, mode.fps_den))?;
        // Drop every pin first. A front camera that also exposes IR will
        // start a second hardware transform and fail with 0xC00D3704.
        let _ = reader.SetStreamSelection(ALL_STREAMS, false);
        for stream in 0..8_u32 {
            let _ = reader.SetStreamSelection(stream, false);
        }
        reader.SetStreamSelection(STREAM, true)?;
        reader.SetCurrentMediaType(STREAM, None, &media_type)?;
    }
    Ok(())
}

fn native_modes(reader: &IMFSourceReader) -> Result<Vec<Mode>, String> {
    let mut modes = Vec::new();
    let mut index = 0_u32;
    loop {
        match unsafe { reader.GetNativeMediaType(STREAM, index) } {
            Ok(media_type) => {
                if let Some(mode) = describe_mode(&media_type, index) {
                    modes.push(mode);
                }
                index = index.saturating_add(1);
            }
            Err(err) if err.code() == MF_E_NO_MORE_TYPES => break,
            Err(err) if index == 0 => return Err(short_camera(&mf_error(&err))),
            Err(_) => break,
        }
    }
    if modes.is_empty() {
        return Err(short_camera("Camera has no supported video mode."));
    }
    Ok(modes)
}

fn describe_mode(media_type: &IMFMediaType, index: u32) -> Option<Mode> {
    let subtype = unsafe { media_type.GetGUID(&MF_MT_SUBTYPE) }.ok()?;
    let format = if subtype == MFVideoFormat_MJPG {
        PixelFormat::Mjpeg
    } else if subtype == MFVideoFormat_NV12 {
        PixelFormat::Nv12
    } else if subtype == MFVideoFormat_YUY2 {
        PixelFormat::Yuy2
    } else if subtype == MFVideoFormat_RGB24 {
        PixelFormat::Rgb24
    } else {
        return None;
    };
    let size = unsafe { media_type.GetUINT64(&MF_MT_FRAME_SIZE) }.ok()?;
    let width = (size >> 32) as u32;
    let height = size as u32;
    let (fps_num, fps_den) = best_rate(media_type)?;
    Some(Mode {
        index,
        width,
        height,
        fps_num,
        fps_den,
        format,
    })
}

fn best_rate(media_type: &IMFMediaType) -> Option<(u32, u32)> {
    // Use the rate the native type advertises. Writing the range maximum
    // asks some integrated cameras for a mode they never listed, and the
    // hardware MFT then refuses to start.
    if let Some(rate) = read_rate(media_type, &MF_MT_FRAME_RATE) {
        return Some(rate);
    }
    let mut best: Option<(u32, u32)> = None;
    for key in [MF_MT_FRAME_RATE_RANGE_MAX, MF_MT_FRAME_RATE_RANGE_MIN] {
        let Some(rate) = read_rate(media_type, &key) else {
            continue;
        };
        best = Some(match best {
            Some(current) if rate_milli(current) >= rate_milli(rate) => current,
            _ => rate,
        });
    }
    best
}

fn read_rate(media_type: &IMFMediaType, key: &windows::core::GUID) -> Option<(u32, u32)> {
    let packed = unsafe { media_type.GetUINT64(key) }.ok()?;
    unpack_ratio(packed)
}

fn rate_milli(rate: (u32, u32)) -> u64 {
    (rate.0 as u64).saturating_mul(1000) / rate.1 as u64
}

fn unpack_ratio(packed: u64) -> Option<(u32, u32)> {
    let numerator = (packed >> 32) as u32;
    let denominator = packed as u32;
    if numerator == 0 || denominator == 0 {
        None
    } else {
        Some((numerator, denominator))
    }
}

fn pack_ratio(numerator: u32, denominator: u32) -> u64 {
    ((numerator as u64) << 32) | denominator as u64
}

/// Keep the sample's contiguous buffer. A sample that is already one
/// buffer is not copied. `ConvertToContiguousBuffer` copies only when
/// the sample is split across several buffers.
fn media_frame(sample: &IMFSample) -> Option<MediaFrame> {
    let buffer = unsafe { sample.ConvertToContiguousBuffer() }.ok()?;
    let length = unsafe { buffer.GetCurrentLength() }.ok()?;
    if length == 0 || length as usize > MAX_FRAME_BYTES {
        return None;
    }
    Some(MediaFrame {
        buffer,
        gate: Mutex::new(()),
    })
}

struct UnlockBuffer<'a>(&'a IMFMediaBuffer);

impl Drop for UnlockBuffer<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Unlock();
        }
    }
}

pub(super) struct MediaFrame {
    buffer: IMFMediaBuffer,
    gate: Mutex<()>,
}

// The source reader delivers this buffer on an MTA worker. The windows
// crate does not mark the COM pointer Send. Callers initialise MTA on
// the thread that locks it, and `gate` keeps Lock single-threaded.
unsafe impl Send for MediaFrame {}
unsafe impl Sync for MediaFrame {}

impl MediaFrame {
    pub(super) fn with_pixels<R>(
        &self,
        use_pixels: impl FnOnce(&[u8]) -> R,
    ) -> Result<R, String> {
        let _gate = super::lock(&self.gate);
        ensure_com();
        let mut ptr = ptr::null_mut();
        let mut length = 0_u32;
        unsafe { self.buffer.Lock(&mut ptr, None, Some(&mut length)) }
            .map_err(|err| short_camera(&mf_error(&err)))?;
        let _unlock = UnlockBuffer(&self.buffer);
        if ptr.is_null() || length == 0 || length as usize > MAX_FRAME_BYTES {
            return Err("Could not read the camera frame.".to_string());
        }
        let bytes = unsafe { std::slice::from_raw_parts(ptr, length as usize) };
        Ok(use_pixels(bytes))
    }
}

fn ensure_com() {
    COM.with(|_| {});
}

thread_local! {
    static COM: () = {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
    };
}

#[cfg(test)]
pub(super) fn memory_frame(bytes: &[u8]) -> Result<super::FrameHandle, String> {
    use windows::Win32::Media::MediaFoundation::MFCreateMemoryBuffer;

    if bytes.is_empty() || bytes.len() > MAX_FRAME_BYTES {
        return Err("Could not read the camera frame.".to_string());
    }
    let buffer = unsafe { MFCreateMemoryBuffer(bytes.len() as u32) }
        .map_err(|err| short_camera(&mf_error(&err)))?;
    let mut ptr = ptr::null_mut();
    unsafe { buffer.Lock(&mut ptr, None, None) }
        .map_err(|err| short_camera(&mf_error(&err)))?;
    let _unlock = UnlockBuffer(&buffer);
    if ptr.is_null() {
        return Err("Could not read the camera frame.".to_string());
    }
    unsafe {
        ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
    }
    drop(_unlock);
    unsafe {
        buffer
            .SetCurrentLength(bytes.len() as u32)
            .map_err(|err| short_camera(&mf_error(&err)))?;
    }
    Ok(super::FrameHandle::media(MediaFrame {
        buffer,
        gate: Mutex::new(()),
    }))
}

struct Activates {
    ptr: *mut Option<IMFActivate>,
    count: usize,
}

impl Activates {
    fn get(&self, index: u32) -> Option<IMFActivate> {
        let index = index as usize;
        if self.ptr.is_null() || index >= self.count {
            return None;
        }
        unsafe { (*self.ptr.add(index)).clone() }
    }
}

impl Drop for Activates {
    fn drop(&mut self) {
        if self.ptr.is_null() {
            return;
        }
        unsafe {
            for index in 0..self.count {
                drop(self.ptr.add(index).read());
            }
            CoTaskMemFree(Some(self.ptr.cast()));
        }
        self.ptr = ptr::null_mut();
    }
}

fn enum_devices() -> Result<Activates, String> {
    let attributes = source_attributes()?;
    let mut ptr: *mut Option<IMFActivate> = ptr::null_mut();
    let mut count = 0_u32;
    unsafe { MFEnumDeviceSources(&attributes, &mut ptr, &mut count) }
        .map_err(|err| short_camera(&mf_error(&err)))?;
    Ok(Activates {
        ptr,
        count: count as usize,
    })
}

fn source_attributes() -> Result<IMFAttributes, String> {
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, 1) }
        .map_err(|err| short_camera(&mf_error(&err)))?;
    let attributes = attributes.ok_or_else(|| short_camera("Could not list cameras."))?;
    unsafe {
        attributes.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )
    }
    .map_err(|err| short_camera(&mf_error(&err)))?;
    Ok(attributes)
}

fn reader_attributes(
    callback: &IMFSourceReaderCallback,
    hardware: bool,
) -> Result<IMFAttributes, String> {
    let mut attributes = None;
    unsafe { MFCreateAttributes(&mut attributes, 4) }
        .map_err(|err| short_camera(&mf_error(&err)))?;
    let attributes = attributes.ok_or_else(|| short_camera("Could not open the camera."))?;
    unsafe {
        // Keep the native subtype. A color converter would be a second
        // transform on top of the camera's own hardware MFT.
        attributes
            .SetUINT32(&MF_READWRITE_DISABLE_CONVERTERS, 1)
            .map_err(|err| short_camera(&mf_error(&err)))?;
        attributes
            .SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                u32::from(hardware),
            )
            .map_err(|err| short_camera(&mf_error(&err)))?;
        attributes
            .SetUINT32(&MF_SOURCE_READER_DISCONNECT_MEDIASOURCE_ON_SHUTDOWN, 1)
            .map_err(|err| short_camera(&mf_error(&err)))?;
        attributes
            .SetUnknown(&MF_SOURCE_READER_ASYNC_CALLBACK, callback)
            .map_err(|err| short_camera(&mf_error(&err)))?;
    }
    Ok(attributes)
}

fn is_hresult_resource(err: &Error) -> bool {
    err.code() == MF_E_HW_MFT_FAILED_START_STREAMING || err.code().0 as u32 == RESOURCE_CODE
}

fn mf_error(err: &Error) -> String {
    hresult_text(err.code())
}

fn hresult_text(code: HRESULT) -> String {
    let hex = format!("0x{:08X}", code.0 as u32);
    let message = code.message();
    let message = message.trim();
    if message.is_empty() || message.contains(&hex) {
        if message.is_empty() {
            hex
        } else {
            message.to_string()
        }
    } else {
        format!("{message} ({hex})")
    }
}
