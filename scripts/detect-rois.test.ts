// Operator detect ROI helpers. Run with:
// node scripts/detect-rois.test.ts

import {
	DETECT_SLOT_COUNT,
	DETECT_SLOT_NUMBERS,
	type DetectRoi,
	detectSlotNumber,
	emptyDetectRois,
	parseDetectRois,
	slotColor,
	visibleDetectSlots,
	withAllSlotsDisabled,
	withSlotEnabled,
} from "../src/lib/detect-rois.ts";

let failed = 0;

function check(name: string, condition: boolean, detail = ""): void {
	if (condition) {
		console.log(`ok ${name}`);
		return;
	}
	failed += 1;
	console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
}

check("slot count is 6", DETECT_SLOT_COUNT === 6);
check(
	"slot numbers are 1..6",
	DETECT_SLOT_NUMBERS.join(",") === "1,2,3,4,5,6",
);
check("emptyDetectRois has 6 nulls", emptyDetectRois().length === 6);

const roi = (x: number, enabled = true): DetectRoi => ({
	x,
	y: 0.1,
	w: 0.1,
	h: 0.2,
	enabled,
});

// Older 4-slot config upgrades to 6 slots cleanly.
const upgraded = parseDetectRois([roi(0.1), null, roi(0.3, false), null], null);
check(
	"4-slot array pads to 6 slots",
	upgraded.length === 6 &&
		upgraded[0]?.x === 0.1 &&
		upgraded[2]?.enabled === false &&
		upgraded[4] === null &&
		upgraded[5] === null,
	JSON.stringify(upgraded),
);

// 7th item is ignored, slots 5 and 6 are kept.
const capped = parseDetectRois(
	[roi(0.1), roi(0.2), roi(0.3), roi(0.4), roi(0.5), roi(0.6), roi(0.7)],
	null,
);
check(
	"parseDetectRois keeps slots 1..6 and caps at 6",
	capped.length === 6 && capped[4]?.x === 0.5 && capped[5]?.x === 0.6,
);

check(
	"detectSlotNumber accepts 1..6 and rejects 0 or 7",
	detectSlotNumber(1) === 1 &&
		detectSlotNumber(5) === 5 &&
		detectSlotNumber(6) === 6 &&
		detectSlotNumber(0) === null &&
		detectSlotNumber(7) === null,
);

const strokes = new Set(DETECT_SLOT_NUMBERS.map((slot) => slotColor(slot).stroke));
check("six slot colors are distinct", strokes.size === 6);

// Sparse slots keep their exact slot numbers (e.g. 1, 3, 4 stays 1, 3, 4).
const sparse = parseDetectRois(
	[roi(0.1), null, roi(0.3), roi(0.4), null, null],
	null,
);
check(
	"sparse slots preserve 1, 3, 4 numbering",
	visibleDetectSlots(sparse)
		.map((entry) => entry.slot)
		.join(",") === "1,3,4",
);

const toggledSixth = withSlotEnabled(capped, 6, false);
check(
	"withSlotEnabled toggles slot 6 off",
	toggledSixth[5]?.enabled === false && toggledSixth[4]?.enabled === true,
);

const visible = visibleDetectSlots([
	roi(0.1, true),
	roi(0.2, false),
	null,
	roi(0.4, false),
	roi(0.5, true),
	roi(0.6, false),
]);
check(
	"visibleDetectSlots hides disabled ROIs and keeps enabled ones",
	visible.length === 2 && visible[0]?.slot === 1 && visible[1]?.slot === 5,
	JSON.stringify(visible),
);

const adminVisible = visibleDetectSlots(
	[
		roi(0.1, true),
		roi(0.2, false),
		null,
		roi(0.4, false),
		roi(0.5, true),
		roi(0.6, false),
	],
	true,
);
check(
	"visibleDetectSlots with includeDisabled=true keeps all saved ROIs",
	adminVisible.length === 5 &&
		adminVisible.map((entry) => entry.slot).join(",") === "1,2,4,5,6",
	JSON.stringify(adminVisible),
);

const allOff = withAllSlotsDisabled(capped);
check(
	"withAllSlotsDisabled disables all 6 slots and visibleDetectSlots is empty",
	allOff.every((item) => item?.enabled === false) &&
		visibleDetectSlots(allOff).length === 0,
);

if (failed > 0) {
	console.error(`${failed} failed`);
	process.exit(1);
}
console.log("detect rois ok");
