// Preview crosshair readout and marquee gesture. Run with:
// node scripts/preview-aim.test.ts

import { formatPxMm } from "../src/lib/measure.ts";
import { clampPanelPosition } from "../src/lib/panel-drag.ts";
import {
	defaultPreviewLayers,
	layerSquareClass,
	readPreviewLayers,
	serializePreviewLayers,
	togglePreviewLayer,
} from "../src/lib/preview-layers.ts";
import {
	type MarqueeMark,
	marqueeGesture,
	topMarkAt,
} from "../src/lib/preview-marquee.ts";
import {
	formatStillStatus,
	isSupportedStillFile,
} from "../src/lib/preview-still.ts";

let failed = 0;

function check(name: string, condition: boolean, detail = ""): void {
	if (condition) {
		console.log(`ok ${name}`);
		return;
	}
	failed += 1;
	console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
}

const scale = { mmPerPx: 0.1, width: 1000, height: 750 };

check(
	"crosshair without a scale is pixels only",
	formatPxMm(120.4, 1000, null) === "120 px",
);

check(
	"crosshair uses the camera scale",
	formatPxMm(120, 1000, scale) === "120 px · 12.0 mm",
);

check(
	"a narrower image scales the millimetres",
	formatPxMm(50, 500, scale) === "50 px · 10.0 mm",
);

const under: MarqueeMark = {
	index: 0,
	embed: true,
	x: 0,
	y: 0,
	w: 40,
	h: 40,
};
const over: MarqueeMark = {
	index: 1,
	embed: true,
	x: 10,
	y: 10,
	w: 20,
	h: 20,
};

check(
	"the later box wins the hit test",
	topMarkAt([under, over], 15, 15)?.index === 1,
);
check("empty space hits nothing", topMarkAt([over], 0, 0) === null);

check(
	"a large drag is a crop",
	marqueeGesture(30, 12, over, 8).type === "marquee",
);
check(
	"a short press selects the box",
	marqueeGesture(2, 2, over, 8).type === "select" &&
		(marqueeGesture(2, 2, over, 8) as { index: number }).index === 1,
);
const plain: MarqueeMark = { ...over, embed: false, index: 4 };
check(
	"a short press on a box without an embedding is ignored",
	marqueeGesture(1, 1, plain, 8).type === "ignore",
);
check(
	"a short press on empty space is ignored",
	marqueeGesture(0, 0, null, 8).type === "ignore",
);

check(
	"jpg and png files are accepted by mime or extension",
	isSupportedStillFile("part.jpg", "image/jpeg") &&
		isSupportedStillFile("part.jpeg", "image/jpg") &&
		isSupportedStillFile("part.PNG", "image/png") &&
		isSupportedStillFile("part.jpg", "application/octet-stream") &&
		isSupportedStillFile("part.png", ""),
);

check(
	"unsupported still types and extensions are rejected",
	!isSupportedStillFile("part.gif", "image/gif") &&
		!isSupportedStillFile("part.bmp", "image/bmp") &&
		!isSupportedStillFile("notes.txt", "text/plain") &&
		!isSupportedStillFile("part.webp", ""),
);

check(
	"still status formats filename and dimensions",
	formatStillStatus("bench.jpg", 1920, 1080) === "bench.jpg · 1920×1080" &&
		formatStillStatus("   ", 640, 480) === "Still · 640×480" &&
		formatStillStatus("bench.png", 0, 0) === "bench.png",
);

const insidePos = clampPanelPosition(120, 80, 300, 200, 1000, 700);
check(
	"panel position inside container stays unchanged",
	insidePos.left === 120 && insidePos.top === 80,
);

const negativePos = clampPanelPosition(-45, -20, 300, 200, 1000, 700);
check(
	"negative panel position clamps to top-left",
	negativePos.left === 0 && negativePos.top === 0,
);

const overflowPos = clampPanelPosition(900, 650, 300, 200, 1000, 700);
check(
	"panel position clamps inside right and bottom edges",
	overflowPos.left === 700 && overflowPos.top === 500,
);

const oversizedPanelPos = clampPanelPosition(40, 30, 1200, 900, 1000, 700);
check(
	"oversized panel clamps to origin",
	oversizedPanelPos.left === 0 && oversizedPanelPos.top === 0,
);

const initialLayers = defaultPreviewLayers();
const initialSamOn = defaultPreviewLayers(true);
check(
	"preview layers start with yolo and metrology on and sam follows the setting",
	initialLayers.yolo &&
		initialLayers.metrology &&
		!initialLayers.sam &&
		initialSamOn.sam,
);

const toggledYolo = togglePreviewLayer(initialSamOn, 8, true);
const toggledBoth = togglePreviewLayer(toggledYolo, 9, true);
const toggledSamOff = togglePreviewLayer(toggledBoth, 0, true);
const toggledSamBackOn = togglePreviewLayer(toggledSamOff, 0, true);
const samBlockedWhenDisabled = togglePreviewLayer(initialLayers, 0, false);
const legacyKeysIgnored =
	togglePreviewLayer(initialSamOn, 1, true) === initialSamOn &&
	togglePreviewLayer(initialSamOn, 2, true) === initialSamOn &&
	togglePreviewLayer(initialSamOn, 3, true) === initialSamOn;
check(
	"layer keys 8 and 9 toggle yolo and metrology while 0 toggles sam only when enabled and 1/2/3 are ignored",
	!toggledYolo.yolo &&
		toggledYolo.metrology &&
		!toggledBoth.yolo &&
		!toggledBoth.metrology &&
		!toggledSamOff.sam &&
		toggledSamBackOn.sam &&
		samBlockedWhenDisabled === initialLayers &&
		!samBlockedWhenDisabled.sam &&
		legacyKeysIgnored,
);

const roundTrippedLayers = readPreviewLayers(
	serializePreviewLayers(toggledYolo),
);
const roundTrippedSam = readPreviewLayers(
	JSON.stringify({ yolo: false, metrology: true, sam: false }),
	true,
);
const samOffDespiteLegacyJson = readPreviewLayers(
	JSON.stringify({ yolo: true, metrology: true, sam: true }),
	false,
);
const fallbackLayers = readPreviewLayers("{not-json", true);
check(
	"preview layers restore yolo/metrology while sam always follows the setting",
	!roundTrippedLayers.yolo &&
		roundTrippedLayers.metrology &&
		!roundTrippedLayers.sam &&
		!roundTrippedSam.yolo &&
		roundTrippedSam.metrology &&
		roundTrippedSam.sam &&
		!samOffDespiteLegacyJson.sam &&
		fallbackLayers.yolo &&
		fallbackLayers.metrology &&
		fallbackLayers.sam,
);

check(
	"layer squares style enabled green, disabled red, and reserved grey",
	layerSquareClass(true, true).includes("bg-green-500") &&
		layerSquareClass(false, true).includes("bg-red-600") &&
		layerSquareClass(true, false).includes("bg-neutral-800"),
);

if (failed > 0) {
	console.error(`${failed} failed`);
	process.exit(1);
}
console.log("preview aim ok");
