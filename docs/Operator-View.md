# Operator View

The main screen used on the bench.

## Live view

- The preview is a canvas. It calls `capture_preview` and requests the next JPEG only after the draw finishes.
- The pace follows Display FPS. Preview JPEGs are scaled to fit 1280×720. The camera keeps its selected mode.
- The header shows the capture size and the canvas rate.
- **Start feed** and **Stop feed** turn that preview on and off. Extra clicks are ignored for 1.52 seconds. While locked, the button reads Please wait, is disabled, and draws at half opacity.
- **Measure**, beside Camera, draws a straight line on the live preview or the held snapshot. Each end is a 1px tick perpendicular to the line. The line shows its pixel length. When that camera has a scale from Settings > Camera > Preview, it also shows the length in millimetres. With no scale, it says "No scale set for this camera." Measure does not change the scale.
- **Live** (shown only while admin is unlocked) runs continuous preview-resolution detection on the live camera stream without BoM tally, barcode lookup, or saving results. Moving boxes show plain detector boxes and labels; boxes that stay still for ~1 second trigger a DINOv2 match and show the matched IC and score. Turning Live off or stopping the feed returns to normal snapshot behaviour.
- While detection is running, a green Detecting mark covers the camera pane. The results panel reads Detecting parts...

## Barcode and snapshot

- With Test mode off, the countdown reads a full-resolution raw frame (`capture_snapshot`) when it reaches 0. That still is a separate camera handle, so the preview canvas keeps drawing through the capture. When Settings > Capture > Barcode scan > Disable is on, that countdown does not read the camera, the barcode ROI outline is hidden, and the code field is focused. Enter looks up the typed code. A returned BoM freezes the live feed, stores a snapshot, and runs the same detection as a barcode hit. Turning Disable off resumes the camera read and the outline.
- Rust crops that frame to the saved barcode ROI when one is set. The page first tries the native detector and ZXing on the preview JPEG, then Rust (`decode_barcode`, QR and Code 39). A crop whose long edge is over 1920 pixels is halved until it fits, and that smaller image is read first. One trailing slash is removed.
- A code that matches the BoM holds the current preview JPEG over the canvas. A typed job card that returns a BoM holds that same preview, then stores a raw snapshot. Detection then waits for the motion delay (Settings > Capture, default 400 ms) and runs on the raw frame. The wait does not take a new still. Boxes and IC labels are drawn on top of that preview. When more than one detect slot returned boxes, every slot is drawn, coloured and tagged with that slot number. One slot keeps the usual part colours. The preview slot was not cleared by the snapshot.
- Clear ROI removes the selected slot and packs the remaining regions to the front. The slot outlines and the result panels use that numbering at once. With no slots left, detection uses the full frame. Clicking **Set ROI** in admin mode on a live feed automatically captures a snapshot and enters draw mode showing every saved ROI box.
- The Operator camera view stays unzoomed on the full frame (or active `cROI`) even when kit ROIs are set. While Settings is locked, six squares sit beside Camera when at least one slot has a box. With no saved slot, the squares stay hidden. Grey has no box and does not click, and the pointer stays a normal arrow. Green is on. Red is off, and disabled (red) ROIs stay hidden from the Operator camera overlay (while admin mode shows all saved ROIs). Keys 1–6 toggle a saved slot. Backtick turns every saved slot off. The choice is saved immediately and the next inspection uses it. Detection runs only on slots that are on. When every saved slot is off, the region outlines stay hidden and detection does not use the full frame. Those squares do not move or resize a box.
- **Decode QR / Barcode** uses the same decode path on demand.
- A miss, or a code that is not in the BoM, leaves the live view in place.

## Test mode

When Test mode is on, the countdown does not read the camera. The button reads **Use typed code**. A passing lookup asks for an image file and shows that file. Detection runs on that file.

## Results

The right-hand panel shows pass or fail, the kit, and the parts table (expected quantity against what detection saw). Saved inspections open from the header. Settings > Capture > Do not save Pass / Fail results is on by default, and Test mode writes nothing.

Each box takes the highest DINOv2 catalogue score, the same order Preview Detect shows, and that item code is then compared with the BoM. A best item code on the BoM counts toward the quantity seen. A best item code that is not on the BoM does not count, even when a BoM part is similar and scores lower. A part the catalogue does not recognise does not count. Hovering a rejected box shows the top three catalogue guesses under that box. Leaving the box hides them. The parts table appends the catalogue size to the job-card description when the catalogue has one. The overlay then draws a display-only category. A matched part that is not extra is a solid green badge. With a catalogue size it reads `{IC} {size} - {percent}%`, for example `2BB08C2HZ M8x20 - 91%`. With no size it reads `{IC} - {percent}%`. A near miss is a solid red badge, `WRONG LENGTH` or the metrology note. An extra of a line that is already full is a dashed amber `EXTRA` badge with the IC and size. An unknown part is a dashed purple `UNKNOWN` badge. A wrong part that does not match an open line's size is a dashed purple badge with that part's IC and size. Those colours do not change the quantity seen or the pass or fail banner. When metrology is on, an out-of-spec part keeps its arrowed lines and the red expected/measured note. A mismatch tints the line amber. Moving the pointer inside a finished detection box draws that box's measurement arrows, in or out of spec. On a box that is not a rejected catalogue part, that hover also shows the measured sizes. Leaving the box clears those hover arrows, the size readout, and the catalogue guesses. Other in-spec boxes stay without arrows. The lines do not change the pass or fail banner.

Part rules, when Settings has any, run after the model returns boxes and before those counts and the boxes on the still. A matching parent class is shown as the result IC. A child box used by that match is left out of the BoM count and the pass check, so it does not show as a missing or extra part. The operator overlay hides that child. With admin unlocked, it is a thin grey outline. The result IC keeps its normal box. A rule whose parent or named child is not in that model's class list is skipped. The other rules still run, and the pass or fail result stays on screen. The page then shows a dismissible notice: "Some part rules could not be applied (missing classes). Check Settings." The operator console lists each rule that matched and each rule that was skipped. With no rules, the classes on screen are the ones the model returned.

## ERP panel

When Settings has an ERP name and URL, an amber button slides that page over the vision view. A strip on the left returns to the camera.
