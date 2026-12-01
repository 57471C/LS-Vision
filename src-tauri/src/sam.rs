//! Optional SAM 2.1 Base+ ONNX encoder and decoder sessions.
//!
//! Startup checks the same models directories used by YOLO and DINOv2 for
//! `sam2.1_hiera_base_plus.encoder.onnx` and `sam2.1_hiera_base_plus.decoder.onnx`.
//! Both files must exist to load the pair. When either is missing, both sessions
//! stay unloaded and YOLO/DINOv2 detection continues unchanged.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;

use crate::detect;
use crate::inference_ep::{self, Provider};

pub(crate) const ENCODER_FILE: &str = "sam2.1_hiera_base_plus.encoder.onnx";
pub(crate) const DECODER_FILE: &str = "sam2.1_hiera_base_plus.decoder.onnx";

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

#[cfg(test)]
mod tests {
    use super::*;

    fn lock_for_test() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        LOCK.lock().unwrap_or_else(|err| err.into_inner())
    }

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
}
