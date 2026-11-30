use std::time::Duration;

use super::{Mode, Requested, UvcSettings};

pub(super) struct Device {
    index: u32,
    mode: Mode,
}

impl Device {
    pub(super) fn index(&self) -> u32 {
        self.index
    }

    pub(super) fn modes(&self) -> Vec<Mode> {
        Vec::new()
    }

    pub(super) fn serves(&self, _wanted: Option<Requested>) -> bool {
        false
    }

    pub(super) fn mode(&self) -> Mode {
        self.mode
    }

    pub(super) fn fps(&self) -> Option<f32> {
        None
    }

    pub(super) fn wait_frame(&self, _timeout: Duration) -> Result<super::FrameHandle, String> {
        Err("Camera capture is only available on Windows.".to_string())
    }

    pub(super) fn copy_still(&self, _timeout: Duration) -> Result<super::FrameHandle, String> {
        Err("Camera capture is only available on Windows.".to_string())
    }

    pub(super) fn set_focus(&self, _percent: u32) -> Result<i32, String> {
        Err("Camera capture is only available on Windows.".to_string())
    }

    pub(super) fn set_autofocus(&self) -> Result<(), String> {
        Err("Camera capture is only available on Windows.".to_string())
    }

    pub(super) fn apply_uvc(
        &self,
        _settings: &UvcSettings,
        _phase: &str,
    ) -> Result<(), String> {
        Err("Camera capture is only available on Windows.".to_string())
    }

    pub(super) fn set_exposure_control(
        &self,
        _auto: bool,
        _absolute: i32,
    ) -> Result<i32, String> {
        Err("Camera capture is only available on Windows.".to_string())
    }

    pub(super) fn set_gain_control(&self, _gain: f32) -> Result<i32, String> {
        Err("Camera capture is only available on Windows.".to_string())
    }

    pub(super) fn set_white_balance_control(
        &self,
        _auto: bool,
        _kelvin: i32,
    ) -> Result<i32, String> {
        Err("Camera capture is only available on Windows.".to_string())
    }

    pub(super) fn shutdown(&mut self) {}
}

pub(super) fn startup() -> Result<(), String> {
    Ok(())
}

pub(super) fn shutdown_platform() {}

pub(super) fn list_indexes() -> Result<Vec<u32>, String> {
    Err("Camera capture is only available on Windows.".to_string())
}

pub(super) fn probe_modes(_index: u32) -> Result<Vec<Mode>, String> {
    Err("Camera capture is only available on Windows.".to_string())
}

pub(super) fn open_device(_index: u32, _wanted: Option<Requested>) -> Result<Device, String> {
    Err("Camera capture is only available on Windows.".to_string())
}
