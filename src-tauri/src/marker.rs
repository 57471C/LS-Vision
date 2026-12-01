//! Fetch the model list from an LS-Marker endpoint and download a chosen model
//! into the app data models folder.

use std::error::Error;
use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter};
use url::Url;

use crate::local_config::{self, ActiveModel};

const LIST_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const DOWNLOAD_READ_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_LIST_BYTES: u64 = 8 * 1024 * 1024;
const MAX_MODEL_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ERROR_BODY_BYTES: usize = 8 * 1024;
const MAX_REDIRECTS: usize = 3;
const STREAM_BUF_BYTES: usize = 64 * 1024;
const PROGRESS_CHUNK_BYTES: u64 = 256 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MarkerModel {
    pub name: String,
    pub size: u64,
    pub mtime: Option<Value>,
    pub download_url: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MarkerDownloadProgress {
    name: String,
    downloaded: u64,
    total: Option<u64>,
}

#[tauri::command]
pub async fn list_marker_models(
    base_url: String,
    key: String,
) -> Result<Vec<MarkerModel>, String> {
    let joined =
        tauri::async_runtime::spawn_blocking(move || fetch_marker_models(&base_url, &key)).await;
    match joined {
        Ok(result) => result,
        Err(_) => Err("Could not list models from Marker.".to_string()),
    }
}

#[tauri::command]
pub async fn download_marker_model(
    app: AppHandle,
    base_url: String,
    key: String,
    name: String,
    download_url: String,
) -> Result<ActiveModel, String> {
    let root = local_config::project_root()?;
    let models = local_config::app_models_dir()?;
    let joined = tauri::async_runtime::spawn_blocking(move || {
        let model_label = name.trim().to_string();
        let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
        let mut last_bytes: u64 = 0;
        let mut on_progress = |downloaded: u64, total: Option<u64>| {
            let done = total.is_some_and(|expected| downloaded >= expected);
            let enough_bytes = downloaded.saturating_sub(last_bytes) >= PROGRESS_CHUNK_BYTES;
            let enough_time = last_emit.elapsed() >= PROGRESS_INTERVAL;
            if downloaded == 0 || done || enough_bytes || enough_time {
                last_emit = Instant::now();
                last_bytes = downloaded;
                let _ = app.emit(
                    "marker-download-progress",
                    MarkerDownloadProgress {
                        name: model_label.clone(),
                        downloaded,
                        total,
                    },
                );
            }
        };
        download_and_install_model(
            &root,
            &models,
            &base_url,
            &key,
            &name,
            &download_url,
            &mut on_progress,
        )
    })
    .await;
    match joined {
        Ok(result) => result,
        Err(_) => Err("Could not download the model from Marker.".to_string()),
    }
}

fn fetch_marker_models(base_url: &str, key: &str) -> Result<Vec<MarkerModel>, String> {
    let url = models_list_url(base_url, key)?;
    let mut body = Vec::new();
    let mut noop = |_written: u64, _total: Option<u64>| {};
    http_get_stream(
        &url,
        "application/json",
        key,
        LIST_TIMEOUT,
        LIST_TIMEOUT,
        &mut body,
        MAX_LIST_BYTES,
        &mut noop,
    )?;
    parse_models_json(&body)
}

fn download_and_install_model(
    project_root: &Path,
    models_dir: &Path,
    base_url: &str,
    key: &str,
    name: &str,
    download_url: &str,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<ActiveModel, String> {
    let url = resolve_download_url(base_url, download_url, key)?;
    let dest_name = destination_model_name(name, &url)?;

    fs::create_dir_all(models_dir)
        .map_err(|err| format!("Could not create the models folder: {err}"))?;
    let root_dir = models_dir
        .canonicalize()
        .map_err(|err| format!("Could not read the models folder: {err}"))?;
    let dest = root_dir.join(&dest_name);
    if dest.parent() != Some(root_dir.as_path()) {
        return Err("Choose an .onnx or .pt model file.".to_string());
    }
    if let Ok(resolved) = dest.canonicalize()
        && !resolved.starts_with(&root_dir)
    {
        return Err("Could not save the model.".to_string());
    }

    let partial = root_dir.join(format!(".{dest_name}.partial"));
    let _ = fs::remove_file(&partial);

    eprintln!("[marker] downloading {url}");

    let fail_with_url = |err: String| -> String {
        eprintln!("[marker] download failed ({url}): {err}");
        format!("{err}\nURL: {url}")
    };

    let written = {
        let file = File::create(&partial)
            .map_err(|err| format!("Could not write the model file: {err}"))?;
        let mut writer = BufWriter::new(file);
        let result = http_get_stream(
            &url,
            "*/*",
            key,
            DOWNLOAD_CONNECT_TIMEOUT,
            DOWNLOAD_READ_TIMEOUT,
            &mut writer,
            MAX_MODEL_BYTES,
            on_progress,
        );
        match result {
            Ok(bytes) => {
                if let Err(err) = writer.flush() {
                    drop(writer);
                    let _ = fs::remove_file(&partial);
                    return Err(format!("Could not write the model file: {err}"));
                }
                bytes
            }
            Err(err) => {
                drop(writer);
                let _ = fs::remove_file(&partial);
                return Err(fail_with_url(err));
            }
        }
    };

    if written == 0 {
        let _ = fs::remove_file(&partial);
        return Err(fail_with_url("Downloaded model file is empty.".to_string()));
    }
    if dest_name.to_ascii_lowercase().ends_with(".onnx")
        && local_config::looks_like_onnx_model(&partial).is_err()
    {
        let _ = fs::remove_file(&partial);
        return Err(fail_with_url(
            "Downloaded file is not a valid ONNX model.".to_string(),
        ));
    }

    on_progress(written, Some(written));
    crate::detect::forget_session();
    if let Err(err) = local_config::replace_model_file(&partial, &dest) {
        let _ = fs::remove_file(&partial);
        return Err(err);
    }
    if let Ok(file) = fs::File::options().write(true).open(&dest) {
        let _ = file.set_modified(SystemTime::now());
    }

    let mut saved = local_config::store_active_model(project_root, models_dir, &dest_name)?;
    crate::detect::forget_session();
    saved.message = format!(
        "Downloaded {dest_name}. Active model is {}.",
        saved.active
    );
    Ok(saved)
}

fn scheme_error() -> String {
    "Marker base URL must start with http:// or https://.".to_string()
}

fn parse_base_url(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter the Marker base URL.".to_string());
    }
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return Err(scheme_error());
    }
    let parsed = Url::parse(trimmed).map_err(|_| scheme_error())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err(scheme_error());
    }
    Ok(parsed)
}

fn header_safe(value: &str) -> bool {
    !value
        .bytes()
        .any(|byte| byte == b'\r' || byte == b'\n' || byte == 0)
}

fn same_origin(left: &Url, right: &Url) -> bool {
    left.scheme() == right.scheme()
        && left.host_str() == right.host_str()
        && left.port_or_known_default() == right.port_or_known_default()
}

fn models_list_url(base_url: &str, key: &str) -> Result<Url, String> {
    let base = parse_base_url(base_url)?;
    if !header_safe(key) {
        return Err("Marker key must be a single line.".to_string());
    }
    let root = base_url.trim().trim_end_matches('/');
    let mut url = Url::parse(&format!("{root}/models.json")).map_err(|_| scheme_error())?;
    if !same_origin(&url, &base) {
        return Err(scheme_error());
    }
    url.query_pairs_mut().append_pair("key", key.trim());
    Ok(url)
}

fn resolve_download_url(base_url: &str, download_url: &str, key: &str) -> Result<Url, String> {
    let base = parse_base_url(base_url)?;
    if !header_safe(key) {
        return Err("Marker key must be a single line.".to_string());
    }
    let raw = download_url.trim();
    if raw.is_empty() {
        return Err("Model download URL is missing.".to_string());
    }
    if !header_safe(raw) {
        return Err("Model download URL is invalid.".to_string());
    }
    if raw.starts_with("//") {
        return Err("Model download URL must stay on the Marker host.".to_string());
    }
    let joined = if raw.starts_with("http://") || raw.starts_with("https://") {
        raw.to_string()
    } else {
        let root = base_url.trim().trim_end_matches('/');
        if raw.starts_with('/') {
            format!("{root}{raw}")
        } else {
            format!("{root}/{raw}")
        }
    };
    let mut url =
        Url::parse(&joined).map_err(|_| "Model download URL is invalid.".to_string())?;
    if !same_origin(&url, &base) {
        return Err("Model download URL must stay on the Marker host.".to_string());
    }
    let key_trimmed = key.trim();
    let has_key = url
        .query_pairs()
        .any(|(name, value)| name == "key" && !value.trim().is_empty());
    if !key_trimmed.is_empty() && !has_key {
        let encoded_key: String =
            url::form_urlencoded::byte_serialize(key_trimmed.as_bytes()).collect();
        let next_query = match url.query() {
            Some(existing) if !existing.is_empty() => format!("{existing}&key={encoded_key}"),
            _ => format!("key={encoded_key}"),
        };
        url.set_query(Some(&next_query));
    }
    Ok(url)
}

fn model_extension(raw: &str) -> Option<&'static str> {
    let ext = Path::new(raw.trim()).extension()?.to_str()?;
    if ext.eq_ignore_ascii_case("onnx") {
        Some("onnx")
    } else if ext.eq_ignore_ascii_case("pt") {
        Some("pt")
    } else {
        None
    }
}

fn url_model_extension(url: &Url) -> Option<&'static str> {
    for (name, value) in url.query_pairs() {
        if name == "path"
            && let Some(ext) = model_extension(&value)
        {
            return Some(ext);
        }
    }
    model_extension(url.path())
}

fn destination_model_name(name: &str, url: &Url) -> Result<String, String> {
    if name.contains('\0') {
        return Err("Choose an .onnx or .pt model file.".to_string());
    }
    if let Some(cleaned) = local_config::clean_model_name(name) {
        return Ok(cleaned);
    }
    let mut parts = Vec::new();
    for segment in name.trim().split(['/', '\\']) {
        if segment == "." || segment == ".." {
            return Err("Choose an .onnx or .pt model file.".to_string());
        }
        let cleaned: String = segment
            .chars()
            .filter(|ch| {
                !ch.is_control() && !matches!(ch, ':' | '*' | '?' | '"' | '<' | '>' | '|')
            })
            .collect();
        let trimmed = cleaned.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed.to_string());
        }
    }
    if parts.is_empty() {
        return Err("Choose an .onnx or .pt model file.".to_string());
    }
    let mut candidate = parts.join("-");
    if model_extension(&candidate).is_none()
        && let Some(ext) = url_model_extension(url)
    {
        candidate = format!("{candidate}.{ext}");
    }
    local_config::clean_model_name(&candidate)
        .ok_or_else(|| "Choose an .onnx or .pt model file.".to_string())
}

fn scrub(text: &str, secret: &str) -> String {
    let mut out = text.to_string();
    let trimmed = secret.trim();
    if !trimmed.is_empty() {
        let encoded: String =
            url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect();
        if !encoded.is_empty() {
            out = out.replace(&encoded, "********");
        }
        out = out.replace(trimmed, "********");
    }
    if !secret.is_empty() && secret != trimmed {
        out = out.replace(secret, "********");
    }
    out
}

fn clip(text: &str) -> String {
    text.chars().take(200).collect()
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.trim().to_string(),
        Value::Number(number) => number.to_string(),
        Value::Bool(true) => "true".to_string(),
        Value::Bool(false) => "false".to_string(),
        _ => String::new(),
    }
}

fn ci_get<'a>(object: &'a serde_json::Map<String, Value>, names: &[&str]) -> Option<&'a Value> {
    for name in names {
        if let Some((_, value)) = object
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
        {
            return Some(value);
        }
    }
    None
}

fn ci_text(object: &serde_json::Map<String, Value>, names: &[&str]) -> String {
    ci_get(object, names).map(scalar_text).unwrap_or_default()
}

fn parse_u64(value: Option<&Value>) -> u64 {
    let Some(val) = value else {
        return 0;
    };
    match val {
        Value::Number(num) => {
            if let Some(u) = num.as_u64() {
                u
            } else if let Some(f) = num.as_f64() {
                if f.is_finite() && f >= 0.0 {
                    f as u64
                } else {
                    0
                }
            } else {
                0
            }
        }
        Value::String(text) => text.trim().parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}

fn parse_mtime(value: Option<&Value>) -> Option<Value> {
    let val = value?;
    match val {
        Value::Number(_) => Some(val.clone()),
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(Value::String(trimmed.to_string()))
            }
        }
        _ => None,
    }
}

fn models_array(payload: &Value) -> Option<&Vec<Value>> {
    if let Some(list) = payload.as_array() {
        return Some(list);
    }
    let object = payload.as_object()?;
    for name in ["models", "items", "files", "data"] {
        if let Some(list) = ci_get(object, &[name]).and_then(Value::as_array) {
            return Some(list);
        }
    }
    None
}

fn parse_models_json(body: &[u8]) -> Result<Vec<MarkerModel>, String> {
    let payload: Value =
        serde_json::from_slice(body).map_err(|_| "Marker returned invalid JSON.".to_string())?;
    let Some(list) = models_array(&payload) else {
        return Err("Marker response did not contain a models list.".to_string());
    };
    let mut models = Vec::new();
    for entry in list {
        let Some(object) = entry.as_object() else {
            continue;
        };
        let name = ci_text(object, &["name", "filename", "file"]);
        let download_url = ci_text(object, &["downloadUrl", "download_url", "url", "href"]);
        if name.is_empty() || download_url.is_empty() {
            continue;
        }
        let size = parse_u64(ci_get(object, &["size", "bytes", "sizeBytes"]));
        let mtime = parse_mtime(ci_get(
            object,
            &["mtime", "modified", "updatedAt", "lastModified"],
        ));
        models.push(MarkerModel {
            name,
            size,
            mtime,
            download_url,
        });
    }
    Ok(models)
}

fn payload_message(payload: &Value) -> String {
    let Some(object) = payload.as_object() else {
        return String::new();
    };
    for name in ["message", "error", "title", "detail"] {
        let Some(value) = ci_get(object, &[name]) else {
            continue;
        };
        let text = scalar_text(value);
        if !text.is_empty() {
            return text;
        }
    }
    String::new()
}

fn error_detail(body: &[u8], key: &str) -> String {
    if let Ok(payload) = serde_json::from_slice::<Value>(body) {
        let detail = payload_message(&payload);
        if detail.is_empty() {
            return String::new();
        }
        return clip(&scrub(&detail, key));
    }
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    clip(&scrub(trimmed, key))
}

fn status_error(status: u16, body: &[u8], key: &str) -> String {
    let detail = error_detail(body, key);
    let base = match status {
        401 | 403 => format!("Marker rejected the key (HTTP {status})."),
        404 => "Marker endpoint not found (HTTP 404).".to_string(),
        _ => format!("Marker returned HTTP {status}."),
    };
    if detail.is_empty() {
        base
    } else {
        format!("{base} {detail}")
    }
}

fn is_timeout(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    )
}

fn timeout_message() -> String {
    "Marker did not respond in time.".to_string()
}

fn map_io(err: std::io::Error, key: &str) -> String {
    if is_timeout(&err) {
        return timeout_message();
    }
    if err.kind() == std::io::ErrorKind::UnexpectedEof {
        return "Could not reach Marker. The connection closed before a response.".to_string();
    }
    let text = scrub(&err.to_string(), key);
    let text = if text.trim().is_empty() {
        "connection failed".to_string()
    } else {
        text
    };
    format!("Could not reach Marker. {text}")
}

fn map_tls(err: &native_tls::Error, key: &str) -> String {
    let mut source = err.source();
    while let Some(item) = source {
        if let Some(io_err) = item.downcast_ref::<std::io::Error>()
            && is_timeout(io_err)
        {
            return timeout_message();
        }
        source = item.source();
    }
    let text = scrub(&err.to_string(), key);
    let text = if text.trim().is_empty() {
        "connection failed".to_string()
    } else {
        text
    };
    format!("Could not reach Marker. {text}")
}

enum ReadFail {
    Io(std::io::Error),
    Closed,
    Invalid,
    TooLarge,
}

fn map_read(err: ReadFail, key: &str) -> String {
    match err {
        ReadFail::Io(err) => map_io(err, key),
        ReadFail::Closed => {
            "Could not reach Marker. The connection closed before a response.".to_string()
        }
        ReadFail::Invalid => "Marker returned an invalid HTTP response.".to_string(),
        ReadFail::TooLarge => "Marker response is too large.".to_string(),
    }
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|window| window == b"\r\n\r\n")
}

fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .rev()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.as_str())
}

fn parse_head(head: &[u8]) -> Option<(u16, Vec<(String, String)>)> {
    let text = std::str::from_utf8(head).ok()?;
    let mut lines = text.split("\r\n");
    let status_line = lines.next()?;
    let mut parts = status_line.split(' ');
    let version = parts.next()?;
    if !version.starts_with("HTTP/") {
        return None;
    }
    let code = parts.next()?.parse().ok()?;
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        let (name, value) = line.split_once(':')?;
        headers.push((name.trim().to_string(), value.trim().to_string()));
    }
    Some((code, headers))
}

fn is_chunked(headers: &[(String, String)]) -> bool {
    header_value(headers, "transfer-encoding")
        .is_some_and(|value| value.to_ascii_lowercase().contains("chunked"))
}

fn content_length(headers: &[(String, String)]) -> Result<Option<u64>, ReadFail> {
    let Some(raw) = header_value(headers, "content-length") else {
        return Ok(None);
    };
    let len = raw.trim().parse::<u64>().map_err(|_| ReadFail::Invalid)?;
    Ok(Some(len))
}

fn read_crlf_line<R: Read>(input: &mut R, max: usize) -> Result<String, ReadFail> {
    let mut buf = Vec::new();
    loop {
        if buf.len() > max {
            return Err(ReadFail::TooLarge);
        }
        let mut byte = [0u8; 1];
        match input.read(&mut byte).map_err(ReadFail::Io)? {
            0 => return Err(ReadFail::Closed),
            _ => buf.push(byte[0]),
        }
        if buf.ends_with(b"\r\n") {
            buf.truncate(buf.len() - 2);
            return Ok(String::from_utf8_lossy(&buf).into_owned());
        }
    }
}

fn read_head<R: Read>(reader: &mut R) -> Result<(u16, Vec<(String, String)>, Vec<u8>), ReadFail> {
    let mut pending = Vec::new();
    let mut tmp = [0u8; 4096];
    let split = loop {
        if let Some(index) = find_header_end(&pending) {
            break index;
        }
        if pending.len() > MAX_HEADER_BYTES {
            return Err(ReadFail::TooLarge);
        }
        let read = reader.read(&mut tmp).map_err(ReadFail::Io)?;
        if read == 0 {
            return Err(ReadFail::Closed);
        }
        pending.extend_from_slice(&tmp[..read]);
    };
    if split > MAX_HEADER_BYTES {
        return Err(ReadFail::TooLarge);
    }
    let head = pending[..split].to_vec();
    let prefetch = pending[split + 4..].to_vec();
    let (status, headers) = parse_head(&head).ok_or(ReadFail::Invalid)?;
    Ok((status, headers, prefetch))
}

fn stream_chunked<R: Read, W: Write>(
    input: &mut R,
    sink: &mut W,
    max_bytes: u64,
    total_hint: Option<u64>,
    key: &str,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<u64, String> {
    let mut written: u64 = 0;
    let mut buf = [0u8; STREAM_BUF_BYTES];
    loop {
        let line = read_crlf_line(input, 1024).map_err(|err| map_read(err, key))?;
        let size_text = line.split(';').next().unwrap_or("").trim();
        if size_text.is_empty() {
            return Err(map_read(ReadFail::Invalid, key));
        }
        let chunk_size =
            u64::from_str_radix(size_text, 16).map_err(|_| map_read(ReadFail::Invalid, key))?;
        if chunk_size == 0 {
            loop {
                let trailer =
                    read_crlf_line(input, MAX_HEADER_BYTES).map_err(|err| map_read(err, key))?;
                if trailer.is_empty() {
                    break;
                }
            }
            break;
        }
        if written.saturating_add(chunk_size) > max_bytes {
            return Err(map_read(ReadFail::TooLarge, key));
        }
        let mut remaining = chunk_size;
        while remaining > 0 {
            let want = remaining.min(buf.len() as u64) as usize;
            input
                .read_exact(&mut buf[..want])
                .map_err(|err| map_io(err, key))?;
            sink.write_all(&buf[..want])
                .map_err(|err| format!("Could not write response: {err}"))?;
            remaining -= want as u64;
            written += want as u64;
            on_progress(written, total_hint);
        }
        let mut crlf = [0u8; 2];
        input
            .read_exact(&mut crlf)
            .map_err(|err| map_io(err, key))?;
        if &crlf != b"\r\n" {
            return Err(map_read(ReadFail::Invalid, key));
        }
    }
    Ok(written)
}

fn stream_exact<R: Read, W: Write>(
    input: &mut R,
    sink: &mut W,
    expected: u64,
    key: &str,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<u64, String> {
    let mut written: u64 = 0;
    let mut buf = [0u8; STREAM_BUF_BYTES];
    while written < expected {
        let want = (expected - written).min(buf.len() as u64) as usize;
        let read = input
            .read(&mut buf[..want])
            .map_err(|err| map_io(err, key))?;
        if read == 0 {
            return Err("Marker connection closed before the file finished downloading.".to_string());
        }
        sink.write_all(&buf[..read])
            .map_err(|err| format!("Could not write response: {err}"))?;
        written += read as u64;
        on_progress(written, Some(expected));
    }
    Ok(written)
}

fn stream_to_eof<R: Read, W: Write>(
    input: &mut R,
    sink: &mut W,
    max_bytes: u64,
    key: &str,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<u64, String> {
    let mut written: u64 = 0;
    let mut buf = [0u8; STREAM_BUF_BYTES];
    loop {
        let read = input.read(&mut buf).map_err(|err| map_io(err, key))?;
        if read == 0 {
            break;
        }
        if written.saturating_add(read as u64) > max_bytes {
            return Err(map_read(ReadFail::TooLarge, key));
        }
        sink.write_all(&buf[..read])
            .map_err(|err| format!("Could not write response: {err}"))?;
        written += read as u64;
        on_progress(written, None);
    }
    Ok(written)
}

fn stream_body<R: Read, W: Write>(
    reader: &mut R,
    headers: &[(String, String)],
    prefetch: Vec<u8>,
    sink: &mut W,
    max_bytes: u64,
    key: &str,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<u64, String> {
    let mut input = std::io::Cursor::new(prefetch).chain(reader);
    if is_chunked(headers) {
        return stream_chunked(&mut input, sink, max_bytes, None, key, on_progress);
    }
    if let Some(len) = content_length(headers).map_err(|err| map_read(err, key))? {
        if len > max_bytes {
            return Err(map_read(ReadFail::TooLarge, key));
        }
        on_progress(0, Some(len));
        return stream_exact(&mut input, sink, len, key, on_progress);
    }
    stream_to_eof(&mut input, sink, max_bytes, key, on_progress)
}

fn read_error_body<R: Read>(
    reader: &mut R,
    headers: &[(String, String)],
    prefetch: Vec<u8>,
) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut noop = |_written: u64, _total: Option<u64>| {};
    let _ = stream_body(
        reader,
        headers,
        prefetch,
        &mut buf,
        MAX_ERROR_BODY_BYTES as u64,
        "",
        &mut noop,
    );
    buf
}

fn origin_form(url: &Url) -> String {
    let path = if url.path().is_empty() {
        "/"
    } else {
        url.path()
    };
    match url.query() {
        Some(query) => format!("{path}?{query}"),
        None => path.to_string(),
    }
}

fn host_header(url: &Url) -> String {
    let host = url.host_str().unwrap_or("");
    let host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    match (url.scheme(), url.port()) {
        ("http", Some(port)) if port != 80 => format!("{host}:{port}"),
        ("https", Some(port)) if port != 443 => format!("{host}:{port}"),
        _ => host,
    }
}

fn build_get_request(url: &Url, accept: &str) -> Vec<u8> {
    format!(
        "GET {target} HTTP/1.1\r\n\
         Host: {host}\r\n\
         Accept: {accept}\r\n\
         Accept-Encoding: identity\r\n\
         Connection: close\r\n\
         \r\n",
        target = origin_form(url),
        host = host_header(url),
    )
    .into_bytes()
}

fn connect_tcp(url: &Url, timeout: Duration) -> Result<TcpStream, std::io::Error> {
    let host = url
        .host_str()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing host"))?;
    let port = url.port_or_known_default().unwrap_or(80);
    let mut last = None;
    for addr in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&addr, timeout) {
            Ok(stream) => return Ok(stream),
            Err(err) => last = Some(err),
        }
    }
    Err(last
        .unwrap_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "connection failed")))
}

enum GetOutcome {
    Complete(u64),
    Redirect(Url),
}

fn send_and_stream<S: Read + Write, W: Write>(
    stream: &mut S,
    url: &Url,
    accept: &str,
    key: &str,
    sink: &mut W,
    max_bytes: u64,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<GetOutcome, String> {
    stream
        .write_all(&build_get_request(url, accept))
        .map_err(|err| map_io(err, key))?;
    stream.flush().map_err(|err| map_io(err, key))?;
    let (status, headers, prefetch) = read_head(stream).map_err(|err| map_read(err, key))?;

    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        let Some(location) = header_value(&headers, "location") else {
            return Err(format!("Marker returned redirect HTTP {status} without a location."));
        };
        let next = url
            .join(location.trim())
            .map_err(|_| "Marker returned an invalid redirect URL.".to_string())?;
        if !same_origin(&next, url) {
            return Err("Marker redirected to a different host.".to_string());
        }
        return Ok(GetOutcome::Redirect(next));
    }

    if status != 200 {
        let body = read_error_body(stream, &headers, prefetch);
        return Err(status_error(status, &body, key));
    }

    let written = stream_body(stream, &headers, prefetch, sink, max_bytes, key, on_progress)?;
    Ok(GetOutcome::Complete(written))
}

fn http_get_once<W: Write>(
    url: &Url,
    accept: &str,
    key: &str,
    connect_timeout: Duration,
    read_timeout: Duration,
    sink: &mut W,
    max_bytes: u64,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<GetOutcome, String> {
    let tcp = connect_tcp(url, connect_timeout).map_err(|err| map_io(err, key))?;
    tcp.set_read_timeout(Some(read_timeout))
        .map_err(|err| map_io(err, key))?;
    tcp.set_write_timeout(Some(connect_timeout))
        .map_err(|err| map_io(err, key))?;
    let _ = tcp.set_nodelay(true);
    if url.scheme() == "https" {
        let connector = native_tls::TlsConnector::builder()
            .build()
            .map_err(|err| map_tls(&err, key))?;
        let host = url.host_str().unwrap_or("");
        let mut tls = connector.connect(host, tcp).map_err(|err| match err {
            native_tls::HandshakeError::WouldBlock(_) => timeout_message(),
            native_tls::HandshakeError::Failure(err) => map_tls(&err, key),
        })?;
        send_and_stream(&mut tls, url, accept, key, sink, max_bytes, on_progress)
    } else {
        let mut tcp = tcp;
        send_and_stream(&mut tcp, url, accept, key, sink, max_bytes, on_progress)
    }
}

fn http_get_stream<W: Write>(
    url: &Url,
    accept: &str,
    key: &str,
    connect_timeout: Duration,
    read_timeout: Duration,
    sink: &mut W,
    max_bytes: u64,
    on_progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<u64, String> {
    let mut current = url.clone();
    for _ in 0..=MAX_REDIRECTS {
        match http_get_once(
            &current,
            accept,
            key,
            connect_timeout,
            read_timeout,
            sink,
            max_bytes,
            on_progress,
        )? {
            GetOutcome::Complete(written) => return Ok(written),
            GetOutcome::Redirect(next) => {
                current = next;
            }
        }
    }
    Err("Marker returned too many redirects.".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc;
    use std::thread;

    struct TempProject {
        root: PathBuf,
    }

    impl TempProject {
        fn new(name: &str) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "ls-vision-marker-{name}-{id}-{}",
                std::process::id()
            ));
            fs::create_dir_all(root.join("vision")).unwrap();
            fs::create_dir_all(root.join("models")).unwrap();
            Self { root }
        }

        fn models_dir(&self) -> PathBuf {
            self.root.join("models")
        }
    }

    impl Drop for TempProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn valid_onnx_bytes() -> Vec<u8> {
        let mut bytes = vec![0x08, 0x09, 0x12, 0x04, b't', b'e', b's', b't'];
        bytes.extend_from_slice(&[0u8; 64]);
        bytes
    }

    fn read_http_request_line(stream: &mut TcpStream) -> String {
        let mut buf = Vec::new();
        let mut byte = [0u8; 1];
        while buf.len() < 4096 {
            match stream.read(&mut byte) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    buf.push(byte[0]);
                    if buf.ends_with(b"\r\n\r\n") {
                        break;
                    }
                }
            }
        }
        let text = String::from_utf8_lossy(&buf);
        text.lines().next().unwrap_or("").to_string()
    }

    fn spawn_server(
        responses: Vec<Vec<u8>>,
    ) -> (
        String,
        mpsc::Receiver<String>,
        thread::JoinHandle<()>,
    ) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            for response in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let line = read_http_request_line(&mut stream);
                let _ = tx.send(line);
                let _ = stream.write_all(&response);
                let _ = stream.flush();
            }
        });
        (format!("http://127.0.0.1:{}", addr.port()), rx, handle)
    }

    fn http_response(status: &str, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
        let mut head = format!("HTTP/1.1 {status}\r\n");
        for (name, value) in headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("Connection: close\r\n\r\n");
        let mut out = head.into_bytes();
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn list_models_parses_array_and_wrapper_and_sends_key_query() {
        let array_body = br#"[
            {"name":"kit-v1.onnx","size":123456,"mtime":1733097600,"downloadUrl":"/models/kit-v1.onnx"},
            {"name":"kit-v2.onnx","size":654321,"mtime":"2026-12-01T10:00:00Z","downloadUrl":"/models/kit-v2.onnx"}
        ]"#;
        let wrapper_body = br#"{
            "models": [
                {"name":"wrapped.onnx","size":"42000","mtime":1733097700000,"download_url":"/files/wrapped.onnx"}
            ]
        }"#;
        let responses = vec![
            http_response(
                "200 OK",
                &[
                    ("Content-Type", "application/json"),
                    ("Content-Length", &array_body.len().to_string()),
                ],
                array_body,
            ),
            http_response(
                "200 OK",
                &[
                    ("Content-Type", "application/json"),
                    ("Content-Length", &wrapper_body.len().to_string()),
                ],
                wrapper_body,
            ),
        ];
        let (base_url, rx, handle) = spawn_server(responses);

        let list_a = fetch_marker_models(&base_url, "secret key").unwrap();
        assert_eq!(list_a.len(), 2);
        assert_eq!(list_a[0].name, "kit-v1.onnx");
        assert_eq!(list_a[0].size, 123456);
        assert_eq!(list_a[0].download_url, "/models/kit-v1.onnx");
        assert_eq!(list_a[1].name, "kit-v2.onnx");

        let list_b = fetch_marker_models(&base_url, "k2").unwrap();
        assert_eq!(list_b.len(), 1);
        assert_eq!(list_b[0].name, "wrapped.onnx");
        assert_eq!(list_b[0].size, 42000);
        assert_eq!(list_b[0].download_url, "/files/wrapped.onnx");

        let req_a = rx.recv().unwrap();
        assert_eq!(req_a, "GET /models.json?key=secret+key HTTP/1.1");
        let req_b = rx.recv().unwrap();
        assert_eq!(req_b, "GET /models.json?key=k2 HTTP/1.1");
        handle.join().unwrap();
    }

    #[test]
    fn list_models_bad_key_returns_clear_error_and_scrubs_secret() {
        let err_body = br#"{"error":"Invalid key: super-secret-123"}"#;
        let responses = vec![http_response(
            "401 Unauthorized",
            &[
                ("Content-Type", "application/json"),
                ("Content-Length", &err_body.len().to_string()),
            ],
            err_body,
        )];
        let (base_url, _rx, handle) = spawn_server(responses);

        let err = fetch_marker_models(&base_url, "super-secret-123").unwrap_err();
        assert!(err.contains("Marker rejected the key (HTTP 401)."), "{err}");
        assert!(!err.contains("super-secret-123"), "{err}");
        assert!(err.contains("********"), "{err}");
        handle.join().unwrap();
    }

    #[test]
    fn download_writes_model_and_selects_it_in_config() {
        let project = TempProject::new("download-ok");
        let existing_bytes = valid_onnx_bytes();
        fs::write(project.models_dir().join("existing.onnx"), &existing_bytes).unwrap();
        local_config::save_document(
            &project.root,
            &serde_json::json!({ "model": "existing.onnx" }),
        )
        .unwrap();

        let mut payload = valid_onnx_bytes();
        payload.extend_from_slice(b"EXTRA_WEIGHTS");
        let responses = vec![http_response(
            "200 OK",
            &[
                ("Content-Type", "application/octet-stream"),
                ("Content-Length", &payload.len().to_string()),
            ],
            &payload,
        )];
        let (base_url, rx, handle) = spawn_server(responses);

        let mut last_progress = (0u64, None);
        let mut on_progress = |done: u64, total: Option<u64>| {
            last_progress = (done, total);
        };
        let active = download_and_install_model(
            &project.root,
            &project.models_dir(),
            &base_url,
            "marker-token",
            "kit-v3.onnx",
            "/models/kit-v3.onnx",
            &mut on_progress,
        )
        .unwrap();

        assert_eq!(active.model, "kit-v3.onnx");
        assert_eq!(active.active, "kit-v3.onnx");
        assert!(active.files.contains(&"existing.onnx".to_string()));
        assert!(active.files.contains(&"kit-v3.onnx".to_string()));
        assert!(active.message.starts_with("Downloaded kit-v3.onnx."), "{:?}", active.message);
        assert_eq!(last_progress, (payload.len() as u64, Some(payload.len() as u64)));

        let saved_bytes = fs::read(project.models_dir().join("kit-v3.onnx")).unwrap();
        assert_eq!(saved_bytes, payload);
        assert!(!project.models_dir().join(".kit-v3.onnx.partial").exists());
        assert!(!project.models_dir().join(".kit-v3.onnx.bak").exists());

        let doc = local_config::load_document(&project.root).unwrap();
        assert_eq!(doc["model"], "kit-v3.onnx");

        let req = rx.recv().unwrap();
        assert_eq!(req, "GET /models/kit-v3.onnx?key=marker-token HTTP/1.1");
        handle.join().unwrap();
    }

    #[test]
    fn download_chunked_and_preserves_existing_model_on_failure() {
        let project = TempProject::new("failures");
        let existing_bytes = valid_onnx_bytes();
        fs::write(project.models_dir().join("best.onnx"), &existing_bytes).unwrap();
        local_config::save_document(&project.root, &serde_json::json!({ "model": "best.onnx" }))
            .unwrap();

        // 1) 403 error from server leaves best.onnx untouched
        let responses = vec![
            http_response(
                "403 Forbidden",
                &[("Content-Length", "11")],
                b"bad key abc",
            ),
            // 2) 200 non-ONNX payload is rejected and leaves best.onnx untouched
            http_response(
                "200 OK",
                &[("Content-Length", "16")],
                b"not an onnx file",
            ),
            // 3) Chunked transfer encoding succeeds
            {
                let onnx = valid_onnx_bytes();
                let split = 8;
                let part1 = &onnx[..split];
                let part2 = &onnx[split..];
                let mut body = Vec::new();
                body.extend_from_slice(format!("{:x}\r\n", part1.len()).as_bytes());
                body.extend_from_slice(part1);
                body.extend_from_slice(b"\r\n");
                body.extend_from_slice(format!("{:x}\r\n", part2.len()).as_bytes());
                body.extend_from_slice(part2);
                body.extend_from_slice(b"\r\n0\r\n\r\n");
                http_response("200 OK", &[("Transfer-Encoding", "chunked")], &body)
            },
        ];
        let (base_url, rx, handle) = spawn_server(responses);

        let mut noop = |_: u64, _: Option<u64>| {};
        let err_403 = download_and_install_model(
            &project.root,
            &project.models_dir(),
            &base_url,
            "bad-key",
            "new.onnx",
            "/dl/new.onnx?key=bad-key",
            &mut noop,
        )
        .unwrap_err();
        assert!(err_403.contains("HTTP 403"), "{err_403}");
        assert!(
            err_403.contains(&format!("URL: {base_url}/dl/new.onnx?key=bad-key")),
            "{err_403}"
        );
        assert!(!project.models_dir().join("new.onnx").exists());
        assert_eq!(local_config::load_document(&project.root).unwrap()["model"], "best.onnx");

        let err_invalid = download_and_install_model(
            &project.root,
            &project.models_dir(),
            &base_url,
            "good-key",
            "best.onnx",
            "/dl/best.onnx",
            &mut noop,
        )
        .unwrap_err();
        assert!(err_invalid.contains("not a valid ONNX model"), "{err_invalid}");
        assert!(
            err_invalid.contains(&format!("URL: {base_url}/dl/best.onnx?key=good-key")),
            "{err_invalid}"
        );
        assert_eq!(fs::read(project.models_dir().join("best.onnx")).unwrap(), existing_bytes);
        assert!(!project.models_dir().join(".best.onnx.partial").exists());

        // Path traversal and cross-origin URLs are rejected before any request
        assert!(
            download_and_install_model(
                &project.root,
                &project.models_dir(),
                &base_url,
                "k",
                "../evil.onnx",
                "/dl/evil.onnx",
                &mut noop,
            )
            .is_err()
        );
        assert!(
            download_and_install_model(
                &project.root,
                &project.models_dir(),
                &base_url,
                "k",
                "evil.onnx",
                "http://other.example/evil.onnx",
                &mut noop,
            )
            .is_err()
        );

        // Chunked download succeeds
        let chunked = download_and_install_model(
            &project.root,
            &project.models_dir(),
            &base_url,
            "k",
            "chunked.onnx",
            "/dl/chunked.onnx",
            &mut noop,
        )
        .unwrap();
        assert_eq!(chunked.active, "chunked.onnx");
        assert_eq!(
            fs::read(project.models_dir().join("chunked.onnx")).unwrap(),
            valid_onnx_bytes()
        );

        let _ = rx.recv().unwrap();
        let _ = rx.recv().unwrap();
        let req3 = rx.recv().unwrap();
        assert_eq!(req3, "GET /dl/chunked.onnx?key=k HTTP/1.1");
        handle.join().unwrap();
    }

    #[test]
    fn unreachable_port_returns_clear_error() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let url = format!("http://127.0.0.1:{port}");
        let err = fetch_marker_models(&url, "secret").unwrap_err();
        assert!(err.starts_with("Could not reach Marker."), "{err}");
    }

    #[test]
    fn resolve_download_url_appends_key_with_ampersand_when_query_exists() {
        let resolved = resolve_download_url(
            "http://marker:8080",
            "/api/system/models-download?path=BB-Parts-v3%2Fweights%2Fbest.onnx",
            "BC3rS5zBuX",
        )
        .unwrap();
        assert_eq!(
            resolved.as_str(),
            "http://marker:8080/api/system/models-download?path=BB-Parts-v3%2Fweights%2Fbest.onnx&key=BC3rS5zBuX"
        );
    }

    #[test]
    fn download_path_query_model_succeeds_and_flattens_path_name() {
        let project = TempProject::new("path-query");
        let payload = valid_onnx_bytes();
        let responses = vec![http_response(
            "200 OK",
            &[
                ("Content-Type", "application/octet-stream"),
                ("Content-Length", &payload.len().to_string()),
            ],
            &payload,
        )];
        let (base_url, rx, handle) = spawn_server(responses);

        let mut noop = |_: u64, _: Option<u64>| {};
        let active = download_and_install_model(
            &project.root,
            &project.models_dir(),
            &base_url,
            "BC3rS5zBuX",
            "BB-Parts-v3/weights/best.onnx",
            "/api/system/models-download?path=BB-Parts-v3%2Fweights%2Fbest.onnx",
            &mut noop,
        )
        .unwrap();

        assert_eq!(active.model, "BB-Parts-v3-weights-best.onnx");
        assert_eq!(active.active, "BB-Parts-v3-weights-best.onnx");
        assert_eq!(
            fs::read(project.models_dir().join("BB-Parts-v3-weights-best.onnx")).unwrap(),
            payload
        );
        let req = rx.recv().unwrap();
        assert_eq!(
            req,
            "GET /api/system/models-download?path=BB-Parts-v3%2Fweights%2Fbest.onnx&key=BC3rS5zBuX HTTP/1.1"
        );
        handle.join().unwrap();
    }
}
