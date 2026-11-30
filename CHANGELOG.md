# Changelog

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
- Hovering a rejected box shows the top three catalogue guesses. They stay off the still otherwise. Measurement arrows for that same hover are unchanged.

## 0.5.2

- A DINO catalogue import stores structured millimetres with each class's length rule, diameter rule, and note. The operator overlay, the BoM line, and View references show the generated size, such as `M8x20` or `130x37 mm`. Metrology checks the fields those rules name. A Dimensions string is not parsed.
- Settings and the DINOv2 catalogue, including crop images, are stored in the results database. The first launch copies `vision/config.local.json` into that database when it has no settings. Settings > Training chooses the DINOv2 model, and the installer bundles both register models.
- After a barcode is accepted, detection waits for the motion delay. The overlay marks a match, a near miss, an extra, and an unknown part. Hovering a finished detection box shows its measurement arrows and measured sizes. Out-of-spec arrows stay visible.
- A typed job card that returns a BoM freezes the live feed and runs that same detection. The camera barcode path is unchanged.
- Preview Detect lists the closest catalogue matches. Append, and a marquee tick, save that crop under the item code the admin enters.

## 0.5.1

- Preview Detect uses the lower of the saved confidence and 0.30, and it draws boxes from every saved detect slot.
- A marquee tick in the camera preview appends that crop to the DINOv2 catalogue.

## 0.5.0

- The operator camera and the camera preview show a green Detecting mark while detection runs.
- Settings > Training > Decoder runs YOLO or RF-DETR. Auto is the default and follows the file name and the ONNX outputs.
- Settings > Capture > Barcode scan > Disable stops the camera barcode read, hides the barcode ROI, and leaves the code field ready for a typed job card.
- A catalogue import merges with the parts already on this PC. Fully replace catalogue asks before it removes anything the archive does not contain.
- The camera preview sets UVC exposure, gain, and focus. Brightness and contrast stay in Settings and are not sent to the camera.
- Metrology follows the catalogue measurement method and draws a dimension line on each measured span. That result does not change the inspection pass or fail.

## 0.3.1

- Settings > Training > Update model copies an `.onnx` file into the AppData models folder and refuses a file that is not ONNX. A missing model is reported on the operator page.
- The operator view draws a ROI marquee for part detection and for the barcode crop.
- The operator page is a shell around OperatorToolbar, CameraView, and ResultsPanel. Shared state is in `src/lib/stores/operator.ts`, and the handlers are in `src/lib/operator/session.ts`.
- ONNX inference resolves the model path and crops to the detect ROI before it runs.
- Settings lists the execution providers this PC can run, keeps the saved choice, and falls back to CPU when a provider fails to start.

## 0.3.0

- Inference, the camera, barcode decode, and BoM lookup run in the Tauri process.
- The Windows installer targets Program Files.
