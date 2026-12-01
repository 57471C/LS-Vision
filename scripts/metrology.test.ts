// Metrology settings and the mismatch note. Run with:
// node scripts/metrology.test.ts

import {
	contourBounds,
	layoutDimensions,
	measurementArrowsVisible,
	METROLOGY_DEFAULTS,
	metrologyDocument,
	metrologyReadout,
	mismatchNote,
	readMetrology,
	readMetrologyResult,
	scaleMetrology,
} from "../src/lib/metrology.ts";

let failed = 0;

function check(name: string, condition: boolean, detail = ""): void {
	if (condition) {
		console.log(`ok ${name}`);
		return;
	}
	failed += 1;
	console.error(`FAIL ${name}${detail ? `: ${detail}` : ""}`);
}

const missing = readMetrology(undefined);
check("missing settings stay off", missing.enabled === false);
check(
	"default margin is 5",
	missing.marginPercent === METROLOGY_DEFAULTS.marginPercent,
);
check("default mode is otsu", missing.thresholdMode === "otsu");
check("default fixed threshold is 128", missing.fixedThreshold === 128);
check("default min area is 200", missing.minContourAreaPx === 200);
check("default length tolerance is 1.5", missing.lengthToleranceMm === 1.5);
check("default diameter tolerance is 0.8", missing.diameterToleranceMm === 0.8);
check("default useSam is true", missing.useSam === true);
check("default samMaskThreshold is 0", missing.samMaskThreshold === 0);
check("default samContourEpsilon is 0.004", missing.samContourEpsilon === 0.004);

const clamped = readMetrology({
	enabled: true,
	marginPercent: 250,
	thresholdMode: "Fixed",
	fixedThreshold: 400,
	minContourAreaPx: -4,
	lengthToleranceMm: 2.25,
	diameterToleranceMm: 0.8,
	useSam: false,
	samMaskThreshold: 25,
	samContourEpsilon: -1,
});
check("enabled stays on", clamped.enabled);
check("margin clamps to 100", clamped.marginPercent === 100);
check("fixed mode is accepted", clamped.thresholdMode === "fixed");
check(
	"fixed threshold outside 0-255 falls back to 128",
	clamped.fixedThreshold === 128,
);
check("negative min area clamps to 0", clamped.minContourAreaPx === 0);
check("length tolerance is kept", clamped.lengthToleranceMm === 2.25);
check("useSam false is kept", clamped.useSam === false);
check("samMaskThreshold clamps to 10", clamped.samMaskThreshold === 10);
check("samContourEpsilon clamps to 0", clamped.samContourEpsilon === 0);

const saved = metrologyDocument(clamped);
check(
	"saved document matches the clamped settings",
	saved.fixedThreshold === 128 &&
		saved.enabled &&
		saved.useSam === false &&
		saved.samMaskThreshold === 10 &&
		saved.samContourEpsilon === 0,
);

const mismatch = {
	status: "DIMENSION_MISMATCH",
	lengthMm: 25.2,
	diameterMm: 6,
	expectedLengthMm: 40,
	expectedDiameterMm: 6,
	expectedLabel: "M6x40",
	note: "Expected M6x40, measured 25.2 mm",
};
check(
	"mismatch note is the expected sentence",
	mismatchNote(mismatch) === "Expected M6x40, measured 25.2 mm",
);
check(
	"a pass has no note",
	mismatchNote({
		status: "pass",
		lengthMm: 40,
		diameterMm: 6,
		note: "ignored",
	}) === "",
);
check("an unrecognized box has no note", mismatchNote(undefined) === "");
check(
	"a result without numbers is dropped",
	readMetrologyResult({ status: "DIMENSION_MISMATCH" }) === undefined,
);

const spanned = readMetrologyResult({
	status: "pass",
	lengthMm: 25.2,
	diameterMm: 6.1,
	spans: [
		{ kind: "length", text: "25.2 mm", x1: 10, y1: 50, x2: 110, y2: 50 },
		{ kind: "diameter", text: "Ø 6.1 mm", x1: 60, y1: 30, x2: 60, y2: 70 },
		{ kind: "", text: "no", x1: 0, y1: 0, x2: 1, y2: 1 },
	],
});
check("a measured span is kept", spanned?.spans?.length === 2);
check("a blank span is dropped", spanned?.spans?.[0]?.text === "25.2 mm");

const scaled = scaleMetrology(spanned, 0.5, 2);
check(
	"spans scale with the preview",
	scaled?.spans?.[0]?.x2 === 55 && scaled?.spans?.[0]?.y2 === 100,
);

const part = { x: 10, y: 30, w: 100, h: 40 };
const classLabel = { x: 10, y: 8, w: 80, h: 16 };
const drawn = layoutDimensions(
	spanned?.spans ?? [],
	false,
	[classLabel],
	{ x: 0, y: 0, w: 220, h: 140 },
	1,
);
check("both measured sides are drawn", drawn.length === 2);
check(
	"a pass line stays neutral",
	drawn.every((mark) => mark.stroke === "#f5f5f5"),
);
check(
	"labels show the measured value",
	drawn.some((mark) => mark.text === "25.2 mm") &&
		drawn.some((mark) => mark.text === "Ø 6.1 mm"),
);
check(
	"arrowheads sit on both ends",
	drawn.every(
		(mark) =>
			mark.head1.startsWith(`${mark.x1},${mark.y1}`) &&
			mark.head2.startsWith(`${mark.x2},${mark.y2}`),
	),
);

function hits(
	a: { x: number; y: number; w: number; h: number },
	b: typeof part,
) {
	return (
		a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y
	);
}

check(
	"labels stay off the part and the class text",
	drawn.every((mark) => {
		const label = {
			x: mark.labelX,
			y: mark.labelY,
			w: mark.labelW,
			h: mark.labelH,
		};
		return !hits(label, part) && !hits(label, classLabel);
	}),
);

const mismatchLines = layoutDimensions(
	spanned?.spans ?? [],
	true,
	[classLabel],
	{ x: 0, y: 0, w: 220, h: 140 },
	1,
);
check(
	"a mismatch tints the line",
	mismatchLines.every(
		(mark) => mark.stroke === "#f59e0b" && mark.labelFill === "#0a0a0a",
	),
);
check(
	"no spans draw nothing",
	layoutDimensions([], false, [], null, 1).length === 0,
);

const washerMarks = layoutDimensions(
	[
		{
			kind: "outer_diameter",
			text: "Ø 8.0 mm",
			x1: 30,
			y1: 48,
			x2: 110,
			y2: 48,
		},
		{
			kind: "inner_diameter",
			text: "Ø 4.0 mm",
			x1: 50,
			y1: 48,
			x2: 90,
			y2: 48,
		},
		{
			kind: "thickness",
			text: "1.6 mm",
			x1: 70,
			y1: 40,
			x2: 70,
			y2: 56,
		},
	],
	false,
	[],
	{ x: 0, y: 0, w: 160, h: 90 },
	1,
);
check(
	"a pass readout uses the span labels",
	metrologyReadout(spanned) === "25.2 mm, Ø 6.1 mm",
);
check(
	"a pass without spans uses length and diameter",
	metrologyReadout({
		status: "pass",
		lengthMm: 40,
		diameterMm: 6,
	}) === "40.0 mm, Ø 6.0 mm",
);
check(
	"a box with no metrology has no readout",
	metrologyReadout(undefined) === "",
);
check("a washer draws each method span", washerMarks.length === 3);
check(
	"an out-of-spec box keeps its arrows",
	measurementArrowsVisible("DIMENSION_MISMATCH", false),
);
check(
	"an in-spec box draws arrows only while hovered",
	!measurementArrowsVisible("pass", false) &&
		measurementArrowsVisible("pass", true),
);
check(
	"a box with no measurement draws no arrows",
	!measurementArrowsVisible(undefined, false),
);
check(
	"diameter labels keep the symbol and thickness does not",
	washerMarks.some((mark) => mark.text === "Ø 8.0 mm") &&
		washerMarks.some((mark) => mark.text === "Ø 4.0 mm") &&
		washerMarks.some((mark) => mark.text === "1.6 mm"),
);

const boltContour: [number, number][] = [
	[60, 75],
	[90, 75],
	[90, 90],
	[240, 90],
	[240, 110],
	[90, 110],
	[90, 125],
	[60, 125],
];
const boltBbox = contourBounds(boltContour);
check(
	"contourBounds computes tight polygon bounds",
	boltBbox?.x === 60 &&
		boltBbox?.y === 75 &&
		boltBbox?.w === 180 &&
		boltBbox?.h === 50 &&
		contourBounds([[0, 0], [10, 10]]) === null,
);
const boltMarks = layoutDimensions(
	[
		{ kind: "length", text: "15.0 mm", x1: 60, y1: 100, x2: 240, y2: 100 },
		{ kind: "diameter", text: "Ø 2.0 mm", x1: 165, y1: 90, x2: 165, y2: 110 },
	],
	true,
	[],
	{ x: 0, y: 0, w: 320, h: 200 },
	1,
	boltContour,
);
const boltDia = boltMarks.find((mark) => mark.kind === "diameter");
const boltLen = boltMarks.find((mark) => mark.kind === "length");
check(
	"sam contour keeps bolt diameter label snug beside the shank instead of past the bolt ends",
	boltDia !== undefined &&
		boltLen !== undefined &&
		boltDia.labelX >= 90 &&
		boltDia.labelX + boltDia.labelW <= 240 &&
		Math.abs(boltDia.labelY + boltDia.labelH / 2 - 100) < 40 &&
		!hits(
			{
				x: boltDia.labelX,
				y: boltDia.labelY,
				w: boltDia.labelW,
				h: boltDia.labelH,
			},
			{
				x: boltLen.labelX,
				y: boltLen.labelY,
				w: boltLen.labelW,
				h: boltLen.labelH,
			},
		),
	JSON.stringify({ boltDia, boltLen }),
);

for (const zoomFactor of [1, 4, 8]) {
	const unit = 1280 / (640 * zoomFactor);
	const zoomed = layoutDimensions(
		[{ kind: "length", text: "25.0 mm", x1: 200, y1: 150, x2: 450, y2: 150 }],
		false,
		[],
		{ x: 0, y: 0, w: 1280, h: 720 },
		unit,
	);
	check(
		`dimension text and box keep constant screen size at zoom ${zoomFactor}x`,
		zoomed.length === 1 &&
			Math.abs(zoomed[0].font / unit - 10) < 0.01 &&
			Math.abs(zoomed[0].labelH / unit - 14) < 0.01,
	);
}

if (failed > 0) {
	throw new Error(`${failed} metrology checks failed`);
}
console.log("metrology tests passed");
