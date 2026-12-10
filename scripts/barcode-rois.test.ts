// Per-slot barcode ROI helpers. Run with:
// node scripts/barcode-rois.test.ts

import {
	BARCODE_SLOT_COUNT,
	BARCODE_SLOT_NUMBERS,
	BARCODE_TRIGGER_COLOR,
	type BarcodeRoi,
	barcodeRoiForSlot,
	barcodeSlotColor,
	emptyBarcodeRois,
	isBarcodeRoiInsideDetectRoi,
	parseBarcodeRois,
	validateBarcodeRoiForSlot,
	visibleBarcodeSlots,
} from "../src/lib/barcode-rois.ts";
import { type DetectRoi, emptyDetectRois } from "../src/lib/detect-rois.ts";

let failed = 0;

function check(name: string, condition: boolean, detail = ""): void {
	if (condition) {
		console.log(`ok ${name}`);
		return;
	}
	failed += 1;
	console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
}

const broi = (x: number, y = 0.1, width = 0.1, height = 0.1): BarcodeRoi => ({
	x,
	y,
	width,
	height,
});

const droi = (
	x: number,
	y = 0.1,
	w = 0.3,
	h = 0.3,
	enabled = true,
): DetectRoi => ({
	x,
	y,
	w,
	h,
	enabled,
});

check("slot count is 6", BARCODE_SLOT_COUNT === 6);
check(
	"slot numbers are 1..6",
	BARCODE_SLOT_NUMBERS.join(",") === "1,2,3,4,5,6",
);
check("emptyBarcodeRois has 6 nulls", emptyBarcodeRois().length === 6);
check(
	"slot 1 uses trigger colour and slots 2..6 differ",
	barcodeSlotColor(1) === BARCODE_TRIGGER_COLOR &&
		barcodeSlotColor(2) !== BARCODE_TRIGGER_COLOR,
);

const legacy = parseBarcodeRois(undefined, broi(0.2));
check(
	"legacy barcodeRoi populates slot 1 when barcodeRois missing",
	legacy.length === 6 &&
		legacy[0]?.x === 0.2 &&
		legacy.slice(1).every((item) => item === null),
);

const sparse = parseBarcodeRois([null, broi(0.4), null, broi(0.7)], broi(0.2));
check(
	"barcodeRois array wins over legacy barcodeRoi without compacting",
	sparse.length === 6 &&
		sparse[0] === null &&
		sparse[1]?.x === 0.4 &&
		sparse[2] === null &&
		sparse[3]?.x === 0.7 &&
		sparse[4] === null &&
		sparse[5] === null,
);

const allNull = parseBarcodeRois(
	[null, null, null, null, null, null],
	broi(0.2),
);
check(
	"barcodeRois all nulls keeps slot 1 null",
	allNull.every((item) => item === null),
);

const capped = parseBarcodeRois(
	[broi(0.1), broi(0.2), broi(0.3), broi(0.4), broi(0.5), broi(0.6), broi(0.7)],
	null,
);
check(
	"parseBarcodeRois caps at 6 slots",
	capped.length === 6 && capped[5]?.x === 0.6,
);

const withFallback = [broi(0.1), null, broi(0.3), null, null, null];
check(
	"barcodeRoiForSlot uses own slot or falls back to slot 1",
	barcodeRoiForSlot(withFallback, 1)?.x === 0.1 &&
		barcodeRoiForSlot(withFallback, 2)?.x === 0.1 &&
		barcodeRoiForSlot(withFallback, 3)?.x === 0.3 &&
		barcodeRoiForSlot(withFallback, 0) === null &&
		barcodeRoiForSlot(withFallback, 7) === null,
);

const detectSlots = emptyDetectRois();
detectSlots[1] = droi(0.4, 0.2, 0.3, 0.3, true);
detectSlots[2] = droi(0.1, 0.5, 0.2, 0.2, false);

check(
	"slot 1 has no detection ROI restriction",
	validateBarcodeRoiForSlot(
		1,
		broi(0.05, 0.05, 0.2, 0.2),
		emptyDetectRois(),
	) === null,
);
check(
	"slot 2 rejected when detect ROI 2 missing",
	validateBarcodeRoiForSlot(
		2,
		broi(0.45, 0.25, 0.1, 0.1),
		emptyDetectRois(),
	) !== null,
);
check(
	"slot 2 rejected when outside detect ROI 2",
	validateBarcodeRoiForSlot(2, broi(0.35, 0.25, 0.1, 0.1), detectSlots) !==
		null &&
		validateBarcodeRoiForSlot(2, broi(0.65, 0.25, 0.1, 0.1), detectSlots) !==
			null,
);
check(
	"slot 2 accepted when inside or on exact boundary of detect ROI 2",
	validateBarcodeRoiForSlot(2, broi(0.45, 0.25, 0.1, 0.1), detectSlots) ===
		null &&
		isBarcodeRoiInsideDetectRoi(broi(0.4, 0.2, 0.3, 0.3), detectSlots[1]),
);

const visRois = [
	broi(0.05),
	broi(0.45, 0.25, 0.1, 0.1),
	broi(0.12, 0.52, 0.1, 0.1),
	null,
	null,
	null,
];
const opVisible = visibleBarcodeSlots(visRois, detectSlots, {
	admin: false,
	fullFrameMode: false,
});
check(
	"operator sees slot 1 and enabled slot 2, hides disabled slot 3",
	opVisible.map((entry) => entry.slot).join(",") === "1,2" &&
		opVisible[0]?.trigger === true &&
		opVisible[1]?.trigger === false,
);

const fullFrameVisible = visibleBarcodeSlots(visRois, detectSlots, {
	admin: false,
	fullFrameMode: true,
});
check(
	"full-frame mode shows barcode slot 1 only",
	fullFrameVisible.map((entry) => entry.slot).join(",") === "1",
);

const adminVisible = visibleBarcodeSlots(visRois, detectSlots, {
	admin: true,
	fullFrameMode: true,
});
check(
	"admin sees all saved barcode slots",
	adminVisible.map((entry) => entry.slot).join(",") === "1,2,3",
);

if (failed > 0) {
	console.error(`${failed} failed`);
	process.exit(1);
}
console.log("barcode rois ok");
