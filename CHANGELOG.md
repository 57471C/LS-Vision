# Changelog

## 0.7.2

- Added full-frame crop ROI (**Set cROI** / **Clear cROI**) in **Settings > Camera > Preview**, persisted as `cropRoi` in `app_config` and applied after `rotate180` at the camera capture boundary so live preview, snapshots, Preview Detect, Operator detect, barcode decode, and metrology see only inside the cROI while keeping calibrated `mmPerPx` (`cropW`) measurements consistent.
- Removed automatic Operator camera view zooming for a single saved kit ROI so the full frame (or active `cROI`) stays visible while ROI overlays, slot toggles, and detection cropping remain unchanged.
- Raised Operator kit ROIs from 4 to 6 slots (toolbar/Settings slot selectors, slot indicator squares, keyboard toggles `1`–`6` and `` ` `` clear, and stored result slot range `1`–`6`), hid disabled (red) ROIs on the Operator view while keeping all saved ROIs visible in admin mode, isolated Preview Detect from Operator kit ROIs (`ignoreDetectRois: true`), and auto-captured a snapshot on admin **Set ROI** from a live feed without the hold-snapshot warning.
- Moved heavy startup ONNX model and SQLite catalogue loading (`dinov2`, `sam`, `catalogue`, `CatalogStore::open`) off the main Tauri `.setup` thread into `spawn_blocking` (registering `CatalogStore::empty_installed()` synchronously so commands remain non-blocking), alongside a light code-health cleanup on `catalogue.rs` and `session.ts`.

## 0.7.1

- Added **From Marker** model listing and download in **Settings > Training** (`marker.rs`, `MarkerModelsModal.svelte`) with remembered Base URL (default `http://marker:8080`) and Key, listing available models (`name`, `size`, `mtime`), streaming button-only downloads into the app data models folder (`app_models_dir`), validating `.onnx` headers, refreshing the Model dropdown, activating the downloaded model, and reporting failures with the requested URL without altering the current model.
- Synced SAM execution for both Preview Detect and Operator BoM detection with the **Settings > Capture > Use SAM outline for metrology** (`metrology.useSam`) checkbox, broadcasting checkbox saves live to open preview windows over `PREVIEW_CHANNEL`, starting preview SAM on when ticked (with an in-session toggle) and keeping it off/disabled when unticked, and moved preview overlay layer toggles/shortcuts from `1`/`2`/`3` to `8` (YOLO), `9` (Metrology), and `0` (SAM) so they do not clash with operator ROI slot keys (`1`–`4` and `` ` ``).
- Warn instead of blocking when appending preview crops (`save_catalogue_crop`) past the recommended 24-crop per-IC limit, showing non-blocking warnings in the preview detections panel while saving and updating the matcher.
- Bundled optional SAM 2.1 Base+ encoder and decoder ONNX models (`models/sam2.1_hiera_base_plus.encoder.onnx` and `models/sam2.1_hiera_base_plus.decoder.onnx`) in the NSIS installer resources when present at build time, and removed unused legacy DINOv2 JSON Tauri commands.

## 0.7.0

- Added optional SAM 2.1 Base+ encoder and decoder session loading on startup (`sam2.1_hiera_base_plus.encoder.onnx` and `sam2.1_hiera_base_plus.decoder.onnx` in the models directory), keeping layer 3 disabled when either file is absent.
- Added preview overlay layer toggles (`1` YOLO, `2` Metrology, `3` SAM) with box-prompted SAM 2.1 cyan contour outlines drawn on Preview Detect when layer 3 is enabled (visual only in preview).
- Added **Use SAM outline for metrology** (`useSam`), optional **Mask threshold** (`samMaskThreshold`, default `0.0`), and **Contour simplification** (`samContourEpsilon`, default `0.004`) in **Settings > Capture > Metrology**, falling back automatically to the YOLO-box + margin path and preserving all per-IC catalogue tolerances.
- Kept SAM metrology calipers and dimension labels anchored inside/around the SAM contour, and routed SAM measurements through each class's `diameter_rule` and `length_rule` (`part_size::measurement_rules`) so bolts measure shank diameter and under-head/overall length rather than head width.
- Added non-blocking warnings on DINOv2 catalogue load and import when any class specifies an unrecognised `diameter_rule`, `length_rule`, `measurementMethod`, or fallback `type`, logged to stderr and surfaced in **Settings > Parts**.
- Added a still image loader and draggable detections panel to **Settings > Camera > Preview**, tightened the preview control bars, and kept all preview overlays (`SAM`, YOLO boxes, calipers, crosshairs, ROI, and text/badges) at a fixed thin stroke width (`1.25 px`) and fixed screen-space scale across zoom levels.

## 0.6.2

- Added a per-camera **Rotate 180°** checkbox in **Settings > Camera**, persisted with that camera's settings and rotating preview, barcode, detection, and snapshot frames by 180° in both the preview window and operator view.
- Added a **Save** button beside Exposure and Gain in the camera preview bar to persist and reapply values (including direct Pylon `exposure_time_us` saving), and synced preview controls with stored settings on open and on Settings updates.
- Added a model confidence cut-off (**Conf**, `0.15`–`0.95`) in the camera preview bar, scoped the **Append** busy state with per-row confirmation/error notes, and removed the legacy preview **Save as reference** button and `save_detection_references` command while keeping the SQLite `dino_catalogue` workflow intact.
- Added top-5 DINOv2 catalogue guesses (`suggest_catalogue_crop`, showing cosine score, IC, and description) above the free-text IC field in the **Save catalogue crop** dialog for unrecognized boxes.
- Sized the UVC Focus slider to `150px`, hid focus and Auto controls when a Basler Pylon camera is active, and added a **References** button in the preview header opening the `dino_catalogue` view.
- Prompted for the admin password before deleting an entire IC and its images from **Settings > Parts > View references**.

## 0.6.1

- Added **Live Demo mode** to the operator view: admin-only `Live` button in the toolbar, preview-resolution detection loop with `Live` / `Live demo` status indicators, and ~1 second stillness tracking before running DINOv2 catalogue/reference matching on settled boxes while moving boxes remain plain detections (without BoM tally, barcode lookup, or results saving).
- Auto-hide the bottom control bar in **Settings > Camera > Preview** and added a `Full res` / `Preview` toggle for full-sensor-resolution viewing during scale setup.
- Modularized `src-tauri/src/camera/` (`pylon.rs`, `pixels.rs`, `session_windows.rs`, `session_stub.rs`) and extracted UI components under `src/lib/camera-preview/` and `src/lib/settings/`.

## 0.6.0

- Added runtime-loaded Basler Pylon camera backend (`PylonBackend`) via `pylon-shimload` (no compile-time Pylon SDK linking), supporting device enumeration, index or optional serial selection, `RGB8`/`BGR8`/`Mono8`/`Bayer*8` conversion, and live exposure and gain updates.
- Added **Settings > Camera > Camera type** (`UVC` / `Basler Pylon`) dropdown and conditional `pylonSettings` controls (`exposureTimeUs`, `gainDb`, `pixelFormat`).
- Bundled Basler Pylon runtime DLLs (`pylon/*.dll`) beside `ls-vision.exe` in the NSIS installer.

## 0.5.4

- The installer places `opencv_world` next to `ls-vision.exe`, so metrology runs on an installed camera snapshot the same way it runs on a still image. A skip or result line is also written to the operator console.

## 0.5.3

- The main detect keeps the highest DINOv2 match, then checks the BoM. A similar BoM part no longer wins when another catalogue part scores higher. That box is a wrong part and does not count toward the quantity seen.
- Hovering a rejected box shows the top three catalogue guesses. They stay off the still otherwise.
- Hovering a finished operator detection box draws its measurement arrows (both in-spec and out-of-spec spans) alongside the size readout; out-of-spec arrows and red notes remain visible without hover.
- Submitting a typed job card in the operator field freezes the live feed, captures a full-resolution snapshot, waits the motion delay, and runs detection the same way a camera barcode hit does (when Test mode is off).
- Tightened Settings layout and added catalogue replace progress display in Settings > Parts.

## 0.5.2

- A DINO catalogue import stores structured millimetres with each class's length rule, diameter rule, and note. The operator overlay, the BoM line, and View references show the generated size, such as `M8x20` or `130x37 mm`. Metrology checks the fields those rules name. A Dimensions string is not parsed.
- Settings and the DINOv2 catalogue, including crop images, are stored in the results database. The first launch copies `vision/config.local.json` into that database when it has no settings. Settings > Training chooses the DINOv2 model, and the installer bundles both register models.
- After a barcode is accepted, detection waits for the motion delay (default 400 ms). The overlay marks a match, a near miss, an extra, and an unknown part.
- Preview Detect lists the closest catalogue matches. Append, and a marquee tick, save that crop under the item code the admin enters.
- Restored the horizontal DINOv2 View references layout with individual crop removal, reordering, reassignment, and set-primary controls.
- Unnamed model classes display as `class N` instead of a bare index, and documentation reflects LS-Marker training and the Rust-only architecture.

## 0.5.1

- Preview Detect uses the lower of the saved confidence and 0.30, and it draws boxes from every saved detect slot.
- A marquee tick in the camera preview appends that crop to the DINOv2 catalogue.
- Full catalogue replace pauses instead of failing when a class exceeds its crop limit, listing thumbnails with Truncate / Keep all controls (and fixing Continue button reactivity once every class is chosen).

## 0.5.0

- The operator camera and the camera preview show a green Detecting mark while detection runs.
- Settings > Training > Decoder runs YOLO or RF-DETR. Auto is the default and follows the file name and the ONNX outputs.
- Settings > Capture > Barcode scan > Disable stops the camera barcode read, hides the barcode ROI, and leaves the code field ready for a typed job card.
- A catalogue import merges with the parts already on this PC. Fully replace catalogue asks before it removes anything the archive does not contain.
- The camera preview sets UVC exposure, gain, and focus. Brightness and contrast stay in Settings and are not sent to the camera.
- Metrology follows the catalogue measurement method and draws a dimension line on each measured span. That result does not change the inspection pass or fail.
- Preview Detect lets admins select an unrecognized or low-score box and save its full-resolution crop into the DINOv2 catalogue.
- Preview Detect writes a YOLO-format `.txt` label file (class `999999`) next to the training image path without opening the filename dialog.
- Pressing `Enter` in the camera preview saves the full-resolution raw frame at JPEG quality 95; the admin Crosshairs control uses a solid red icon button.
- Added a Models folder link beside **Settings > Training > Update model**.

## 0.4.3

- Two-pass DINOv2 catalogue matching scores detections against the loaded BoM first and then the whole catalogue, showing green BoM hits, orange wrong-part badges, and dashed grey unrecognized boxes.
- Grouped the **Not in BoM** list by resolved catalogue item code, reading stored catalogue descriptions first and falling back to the inventory description endpoint when blank.
- Added Stage 1 DINOv2 catalogue matching (`match_box_dino`), showing the top IC and score (`FAST-00124 (94%)`) or `No Match` below `0.50`.
- Moved Update references and View references into **Settings > Parts** above part rules.

## 0.4.2

- Added `.tar` DINOv2 part catalogue import in **Settings > Parts > Update references** and part browsing/deletion in View references.

## 0.4.1

- Restored the admin marquee drag over detected preview stills and added the optional **Crosshairs** toggle with live pixel and millimetre readouts.
- Added the `InspectionCamera` trait with live UVC exposure, gain, focus, and white-balance controls on the open Media Foundation session.
- Added per-camera millimetre scale calibration (**Set scale**) and the **Measure** tool in both the camera preview and operator pane, plus Ultralytics letterbox pad rounding for sensor-pixel boxes.
- Bundled OpenVINO DLLs beside `ls-vision.exe` and configured the build to produce the NSIS installer only.

## 0.4.0

- Added **Settings > Training > Use OpenVINO (Arc)** and plugin DLL registration so YOLO and DINOv2 can run on Intel Arc GPUs, falling back to ONNX Runtime / CPU when unavailable.
- Added optional DINOv2 session loading beside YOLO, reference embedding saving (`dinov2-references.json`), per-IC thresholds, and reference viewing/editing/replacement in Settings.
- Added up to four configurable **detect slots** (`detectRois`) with colour-coded overlays and operator slot toggles (squares beside Camera, keys `1`–`4`, and backtick to disable all).
- Switched barcode decode and detection to read raw RGB frames captured via `capture_snapshot`, leaving the live preview slot untouched.
- Added compressed JPEG snapshot saving for completed inspections and an optional results POST endpoint (`api.resultsPath`), plus Not-in-BoM inventory description lookups (`api.descriptionPath`).
- Excluded child boxes consumed by matching contains part rules from the BoM count, pass check, and operator overlay (kept as thin grey outlines for admins), and added the **Detect** button (`\`) in Settings > Camera > Preview.

## 0.3.5

- Added parent/child **Part rules** in Settings > Parts to rename parent detections to an inventory code based on contained or absent child classes before BoM counts and overlay rendering.

## 0.3.4

- Added snapshot failure banners along the bottom of the camera pane: `"Wrong parts detected"` and `"Too many parts (N extra)"`.
- Marked unexpected classes on the snapshot with a red `X` that blocks a green `PASS` and removed old bench-count summary notes.
- Surfaced model upload errors in Settings > Training, added a configurable confidence threshold (`0.15`–`0.80`), and required exact part count matches for `PASS`.

## 0.3.3

- Added training snapshot capture (`Enter`), manual Focus / Auto focus bar, and `Ctrl+wheel` zoom + `Space+drag` pan in **Settings > Camera > Preview**.
- Stored the job card number alongside saved inspection results and displayed it on the operator screen and Results page.

## 0.3.2

- Added SQLite inspection result storage and the **Results** page (gated behind **Settings > Capture > Do not save Pass / Fail results**, on by default).
- Switched unlocked Settings sections to a two-column layout on wide windows.
- Added the admin-only **Operator Console** drawer and enabled DevTools in release builds.

## 0.3.1

- Settings > Training > Update model copies an `.onnx` file into the AppData models folder and refuses a file that is not ONNX. A missing model is reported on the operator page.
- The operator view draws a ROI marquee for part detection and for the barcode crop.
- The operator page is a shell around OperatorToolbar, CameraView, and ResultsPanel. Shared state is in `src/lib/stores/operator.ts`, and the handlers are in `src/lib/operator/session.ts`.
- ONNX inference resolves the model path and crops to the detect ROI before it runs.
- Settings lists the execution providers this PC can run, keeps the saved choice, and falls back to CPU when a provider fails to start.

## 0.3.0

- Inference, the camera, barcode decode, and BoM lookup run in the Tauri process. The Python vision sidecar was removed.
- Separated preview and snapshot camera handles so snapshots do not stall the live preview canvas, and added a 1.52-second Start/Stop feed click debounce.
- Added native QR `BarcodeDetector` and `@zxing/library` QR decoding in the UI before falling back to Rust (`decode_barcode`, QR and Code 39), plus a configurable **barcode ROI**.
- Added an admin model-switcher menu and active decoder readout to the operator footer, plus an ONNX inference benchmark command in Settings.
- The Windows installer targets Program Files, and a starter user manual was added under `docs/`.

## 0.2.2

- Split Settings into **Camera** (index, resolution, focus, brightness, contrast, always-on-top Preview window) and **Capture** (test mode, scan interval, detect ROI).
- Modularized the Python vision sidecar (`cameras.py`, `barcode.py`, `detect.py`, `bom.py`, `config.py`, `models.py`).
- Added automatic camera discovery and zoomed ROI rendering in the operator view.

## 0.2.1

- Added model selection in Settings > Training and active model reloading.
- Moved camera capture onto a dedicated reader thread so barcode snapshots and decode misses no longer stall the MJPEG stream, and suppressed the sidecar console window.
- Added job-card BoM lookup and rendered detection boxes on held still images.

## 0.2.0

- Integrated YOLO part detection (`POST /detect`) with BoM part-IC comparison, Test mode file detection, and an admin Detect ROI.
- Polished the password-gated Settings page with dark theme styling and Camera, Training, and Database (SQL, JSON, API) sections.

## 0.1.0

- Initial Tauri 2 + SvelteKit bench verification app with live camera feed, Start/Stop feed controls, QR/barcode decoding, JSON and MSSQL BoM lookup, configurable scan interval, snapshot freeze on BoM match, sample-image classical parts detector, and the slide-over amber ERP panel.
