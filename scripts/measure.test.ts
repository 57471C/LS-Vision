// Scale factor and line length. Run with:
// node scripts/measure.test.ts

import {
	assignActiveCamera,
	readCameraScale,
	readCropRoi,
	readUvcSettings,
	retainCameraSettings,
	settingsForCamera,
} from "../src/lib/camera-settings.ts";
import {
	effectiveMmPerPx,
	endTicks,
	finishLine,
	formatReadout,
	formatScale,
	type ImageLine,
	imagePoint,
	lengthMm,
	lineLength,
	measureFrameBox,
	measureReadout,
	parseMillimetres,
	scaleFromLength,
	TICK_HALF_PX,
} from "../src/lib/measure.ts";

let failed = 0;

function check(name: string, condition: boolean, detail = ""): void {
	if (condition) {
		console.log(`ok ${name}`);
		return;
	}
	failed += 1;
	console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
}

const line: ImageLine = { x1: 10, y1: 20, x2: 110, y2: 20 };
check("horizontal line is 100 px", lineLength(line) === 100);

const diagonal = finishLine({ x: 0, y: 0 }, { x: 3, y: 4 });
check("a 5 px line is too short", diagonal === null);
const kept = finishLine({ x: 0, y: 0 }, { x: 8, y: 0 });
check("an 8 px line is kept", kept !== null && lineLength(kept) === 8);

const flatTicks = endTicks(
	{ x1: 10, y1: 20, x2: 110, y2: 20 },
	200,
	100,
	200,
	100,
);
check(
	"a horizontal line has vertical end ticks",
	flatTicks !== null &&
		flatTicks[0].x1 === 10 &&
		flatTicks[0].x2 === 10 &&
		flatTicks[0].y1 === 14 &&
		flatTicks[0].y2 === 26 &&
		flatTicks[1].x1 === 110 &&
		flatTicks[1].y1 === 14,
);
const stretched = endTicks(
	{ x1: 10, y1: 20, x2: 110, y2: 20 },
	200,
	100,
	200,
	200,
	6,
);
check(
	"a stretched view keeps the tick perpendicular on screen",
	stretched !== null &&
		stretched[0].x1 === 10 &&
		stretched[0].x2 === 10 &&
		Math.abs(stretched[0].y2 - stretched[0].y1 - 6) < 1e-9,
);
check(
	"a missing view has no ticks",
	endTicks({ x1: 0, y1: 0, x2: 10, y2: 0 }, 100, 50, 0, 40) === null,
);

const point = imagePoint(
	50,
	25,
	{ left: 0, top: 0, width: 100, height: 50 },
	200,
	100,
);
check(
	"pointer maps into image pixels",
	point !== null && point.x === 100 && point.y === 50,
);
const outside = imagePoint(
	-10,
	80,
	{ left: 0, top: 0, width: 100, height: 50 },
	200,
	100,
);
check(
	"a pointer outside the image clamps",
	outside !== null && outside.x === 0 && outside.y === 100,
);

check("blank length is rejected", parseMillimetres("  ") === null);
check("zero length is rejected", parseMillimetres("0") === null);
check("a comma decimal is accepted", parseMillimetres("12,5") === 12.5);
check(
	"ten metres is the longest accepted length",
	parseMillimetres("10000") === 10000,
);
check("a longer value is rejected", parseMillimetres("10001") === null);

const scale = scaleFromLength(50, 100, 1280, 720);
check(
	"50 mm over 100 px is 0.5 mm/px",
	scale !== null && scale.mmPerPx === 0.5,
);
check(
	"the same image measures 25 mm for 50 px",
	scale !== null && lengthMm(50, 1280, scale) === 25,
);
check(
	"a 3840-wide frame of the same view is one third",
	scale !== null && Math.abs((lengthMm(150, 3840, scale) ?? 0) - 25) < 1e-9,
);
check(
	"effective scale on the calibration image is the stored factor",
	scale !== null && effectiveMmPerPx(scale, 1280) === 0.5,
);
check(
	"the preview label uses mm per pixel",
	scale !== null && formatScale(scale, 1280) === "Scale 0.500 mm/px",
);

const missing = measureReadout(80, 1280, null);
check(
	"no scale names the pixels and does not invent millimetres",
	missing.length === null &&
		missing.message === "No scale set for this camera." &&
		formatReadout(missing) === "80 px. No scale set for this camera.",
);
const present = measureReadout(100, 1280, scale);
check(
	"a stored scale shows pixels and millimetres",
	present.length === "50.0 mm" && formatReadout(present) === "100 px · 50.0 mm",
);

check(
	"a bad scale object is ignored",
	readCameraScale({ mmPerPx: 0, width: 10, height: 10 }) === null,
);
check(
	"a scale round-trips",
	scale !== null && readCameraScale(scale)?.mmPerPx === 0.5,
);

const fitted = measureFrameBox(null, 200, 100, 100, 100);
check(
	"contain centers a square image in a wide pane",
	fitted !== null &&
		fitted.left === 50 &&
		fitted.top === 0 &&
		fitted.width === 100,
);
const zoomed = measureFrameBox(
	{ left: 4, top: 6, width: 80, height: 40 },
	200,
	100,
	100,
	100,
);
check(
	"a zoom box is the image box",
	zoomed !== null && zoomed.left === 4 && zoomed.width === 80,
);

const document: Record<string, unknown> = {
	source: "json",
	camera: {
		index: 0,
		resolution: "1920x1080@30",
		displayFps: 15,
		focus: 40,
		brightness: 55,
		contrast: 45,
	},
};
const first = settingsForCamera(document.camera, 0);
check("a camera with no scale starts unset", first.scale === null);
if (scale) first.scale = scale;
assignActiveCamera(document, first);

const reloaded = JSON.parse(JSON.stringify(document)) as Record<
	string,
	unknown
>;
const again = settingsForCamera(reloaded.camera, 0);
const savedCamera = document.camera as {
	deviceIndex?: number;
	type?: string;
	uvcSettings?: { exposureAbsolute?: number };
};
check(
	"the active camera keeps its driver block and scale",
	savedCamera.deviceIndex === 0 &&
		savedCamera.type === "uvc" &&
		savedCamera.uvcSettings?.exposureAbsolute === 156 &&
		readUvcSettings(savedCamera).focusAbsolute === 25 &&
		readUvcSettings(savedCamera).gain === 0,
);
check(
	"the scale survives a JSON reload",
	again.scale?.mmPerPx === 0.5 &&
		again.scale.width === 1280 &&
		again.focus === 40,
);
check(
	"another camera does not inherit the scale",
	settingsForCamera(reloaded.camera, 1).scale === null,
);

again.resolution = "1280x720@30";
assignActiveCamera(reloaded, again);
const keptScale = settingsForCamera(reloaded.camera, 0);
check(
	"saving another camera field keeps the scale",
	keptScale.resolution === "1280x720@30" && keptScale.scale?.mmPerPx === 0.5,
);

const withExtra = JSON.parse(JSON.stringify(reloaded)) as Record<
	string,
	unknown
>;
const extraCamera = withExtra.camera as Record<string, unknown>;
const extraIndex = extraCamera.byIndex as Record<
	string,
	Record<string, unknown>
>;
extraIndex["0"].note = "keep";
const edited = settingsForCamera(extraCamera, 0);
edited.brightness = 60;
assignActiveCamera(withExtra, edited);
const keptRecord = (
	extraCamera.byIndex as Record<string, Record<string, unknown>>
)["0"];
check(
	"saving camera fields keeps scale and extra record keys",
	keptRecord.note === "keep" &&
		(keptRecord.scale as { mmPerPx: number }).mmPerPx === 0.5 &&
		keptRecord.brightness === 60,
);

const other = settingsForCamera(reloaded.camera, 2);
other.scale = scaleFromLength(10, 40, 640, 480);
retainCameraSettings(reloaded, other);
const second = settingsForCamera(reloaded.camera, 2).scale;
check(
	"a second camera keeps its own scale",
	second?.mmPerPx === 0.25 &&
		second.width === 640 &&
		settingsForCamera(reloaded.camera, 0).scale?.width === 1280,
);
check(
	"storing another camera does not change the active resolution",
	settingsForCamera(reloaded.camera, 0).resolution === "1280x720@30",
);

const tickSample: ImageLine = { x1: 120, y1: 180, x2: 320, y2: 330 };
for (const zoomFactor of [1, 4, 8]) {
	const fitW = 640;
	const fitH = 360;
	const viewW = fitW * zoomFactor;
	const viewH = fitH * zoomFactor;
	const zoomedTicks = endTicks(tickSample, 1280, 720, viewW, viewH);
	const screenTickLen = zoomedTicks
		? Math.hypot(
				((zoomedTicks[0].x2 - zoomedTicks[0].x1) * viewW) / 1280,
				((zoomedTicks[0].y2 - zoomedTicks[0].y1) * viewH) / 720,
			)
		: 0;
	check(
		`endTicks keeps on-screen tick length constant at ${zoomFactor}x zoom`,
		Math.abs(screenTickLen - TICK_HALF_PX * 2) < 1e-9,
	);
}

const unzoomedRect = { left: 100, top: 40, width: 640, height: 360 };
const zoomLevel = 4;
const panOffset = { x: -420, y: -180 };
const zoomedRect = {
	left: unzoomedRect.left + panOffset.x,
	top: unzoomedRect.top + panOffset.y,
	width: unzoomedRect.width * zoomLevel,
	height: unzoomedRect.height * zoomLevel,
};
// Same image point (320, 180) and (640, 180) in 1280x720 coordinates under 1x and 4x+pan rects.
const p1Zoom1 = imagePoint(
	unzoomedRect.left + (320 / 1280) * unzoomedRect.width,
	unzoomedRect.top + (180 / 720) * unzoomedRect.height,
	unzoomedRect,
	1280,
	720,
);
const p2Zoom1 = imagePoint(
	unzoomedRect.left + (640 / 1280) * unzoomedRect.width,
	unzoomedRect.top + (180 / 720) * unzoomedRect.height,
	unzoomedRect,
	1280,
	720,
);
const p1Zoom4 = imagePoint(
	zoomedRect.left + (320 / 1280) * zoomedRect.width,
	zoomedRect.top + (180 / 720) * zoomedRect.height,
	zoomedRect,
	1280,
	720,
);
const p2Zoom4 = imagePoint(
	zoomedRect.left + (640 / 1280) * zoomedRect.width,
	zoomedRect.top + (180 / 720) * zoomedRect.height,
	zoomedRect,
	1280,
	720,
);
const line1 = p1Zoom1 && p2Zoom1 ? finishLine(p1Zoom1, p2Zoom1) : null;
const line4 = p1Zoom4 && p2Zoom4 ? finishLine(p1Zoom4, p2Zoom4) : null;
const scale1 = line1 ? scaleFromLength(40, lineLength(line1), 1280, 720) : null;
const scale4 = line4 ? scaleFromLength(40, lineLength(line4), 1280, 720) : null;
check(
	"zoomed and panned rect produces the exact same image pixel length and mmPerPx",
	line1 !== null &&
		line4 !== null &&
		scale1 !== null &&
		scale4 !== null &&
		Math.abs(lineLength(line1) - lineLength(line4)) < 1e-9 &&
		Math.abs(scale1.mmPerPx - scale4.mmPerPx) < 1e-12,
);

const validCroi = readCropRoi({ x: 0.1, y: 0.2, w: 0.5, h: 0.6 });
const invalidCroi = readCropRoi({ x: 0.7, y: 0.1, w: 0.5, h: 0.5 });
check(
	"readCropRoi validates bounds and rejects overflow",
	validCroi !== null &&
		validCroi.w === 0.5 &&
		invalidCroi === null &&
		readCropRoi(null) === null,
);

const croppedScale = scaleFromLength(50, 500, 960, 540, 0.5);
const uncroppedFromCropped = croppedScale
	? effectiveMmPerPx(croppedScale, 1920, 1)
	: null;
const croppedFromUncropped = effectiveMmPerPx(
	{ mmPerPx: 0.1, width: 1920, height: 1080 },
	960,
	0.5,
);
check(
	"scaleFromLength and effectiveMmPerPx stay consistent across cROI changes",
	croppedScale !== null &&
		croppedScale.cropW === 0.5 &&
		uncroppedFromCropped !== null &&
		Math.abs(uncroppedFromCropped - 0.1) < 1e-9 &&
		croppedFromUncropped !== null &&
		Math.abs(croppedFromUncropped - 0.1) < 1e-9,
);

if (failed > 0) {
	console.error(`${failed} failed`);
	process.exit(1);
}
console.log("measure tests passed");
