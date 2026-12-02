<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Biome 2.4 does not treat Svelte template references as uses

import { invoke } from "@tauri-apps/api/core";
import { onMount } from "svelte";
import {
	type CropRoi,
	readCameraScale,
	readCropRoi,
	settingsForCamera,
} from "$lib/camera-settings";
import {
	badgeStyle,
	type CatalogMatch,
	dinoGuessLine,
	overlayLabel,
	type TwoPassMatch,
} from "$lib/catalog-match";
// biome-ignore lint/correctness/noUnusedImports: the template uses this component
import DetectingOverlay from "$lib/DetectingOverlay.svelte";
// biome-ignore lint/correctness/noUnusedImports: the template uses this component
import DimensionMarks from "$lib/DimensionMarks.svelte";
import { type DetectRoi, overlayDetections, slotColor } from "$lib/detect-rois";
// biome-ignore lint/correctness/noUnusedImports: the template uses this component
import MeasureOverlay from "$lib/MeasureOverlay.svelte";
import {
	type CameraScale,
	formatReadout,
	type ImageLine,
	lineLength,
	type MeasureDraw,
	measureFrameBox,
	measureReadout,
} from "$lib/measure";
import {
	type DimensionMark,
	layoutDimensions,
	measurementArrowsVisible,
	metrologyReadout,
	metrologySpans,
	mismatchNote,
	readMetrologyResult,
} from "$lib/metrology";
import { type Residual, residualStyle } from "$lib/operator/residual";
import {
	detectionCounts,
	extraPartCount,
	hasUnexpected,
} from "$lib/operator/verdict";
import { type LiveDemoBox, useOperator } from "$lib/stores/operator";

const PREVIEW_CHANNEL = "ls-vision-camera-preview";

const {
	barcodeOverlay,
	cameraFeedOn,
	camerasMissing,
	onRoiPointerDown,
	onRoiPointerMove,
	onRoiPointerUp,
	operator,
	refs,
	rememberPaneSize,
	resumeLiveFeed,
	toggleDetectSlot,
	zoom,
} = useOperator();

type SnapshotView = {
	kitCode: string;
	image: string;
	takenAt: string;
	detected?: boolean;
};

type Detection = {
	ic: string;
	confidence: number;
	bbox: number[];
	consumed?: boolean;
	slot?: number;
	catalogMatch?: CatalogMatch;
	twoPass?: TwoPassMatch;
	metrology?: unknown;
	residual?: Residual;
};

type DetectionMark = {
	key: string;
	ic: string;
	color: string;
	x: number;
	y: number;
	w: number;
	h: number;
	label: string;
	labelX: number;
	labelY: number;
	labelW: number;
	labelH: number;
	unexpected: boolean;
	child: boolean;
	dashed: boolean;
	labelInk: string;
	slot?: number;
	note: string;
	noteX: number;
	noteY: number;
	noteW: number;
	noteH: number;
	noteFill: string;
	noteKind: string;
	residual: string;
	// Present even when the arrows are hidden, so hover can say why none drew.
	spanCount: number;
	rawSpanCount: number;
	measureStatus: string;
	dimensions: DimensionMark[];
};

type LiveDemoMark = {
	id: number;
	color: string;
	x: number;
	y: number;
	w: number;
	h: number;
	label: string;
	labelX: number;
	labelY: number;
	labelW: number;
	labelH: number;
	labelInk: string;
	slot?: number;
};

// OpenCV stored these as BGR.
const PART_COLORS = [
	"rgb(60, 180, 0)",
	"rgb(255, 165, 0)",
	"rgb(0, 140, 255)",
	"rgb(230, 60, 60)",
	"rgb(200, 60, 200)",
	"rgb(200, 200, 0)",
	"rgb(0, 180, 180)",
	"rgb(255, 100, 0)",
];
const BOX_STROKE = 2;
const CHILD_STROKE = 1;
const LABEL_FONT = 12;
const LABEL_PAD_X = 4;
const LABEL_PAD_Y = 3;

function imageLoaded(event: Event) {
	const image =
		event.currentTarget instanceof HTMLImageElement
			? event.currentTarget
			: null;
	rememberPaneSize(image);
}

function rawSpanCount(value: unknown): number {
	if (!value || typeof value !== "object") return 0;
	const spans = (value as { spans?: unknown }).spans;
	return Array.isArray(spans) ? spans.length : 0;
}

function colorForIc(ic: string): string {
	const bytes = new TextEncoder().encode(ic);
	let total = 0;
	for (const byte of bytes) total += byte;
	return PART_COLORS[total % PART_COLORS.length];
}

function paneProjection(
	paneWidth: number,
	paneHeight: number,
	frameWidth: number,
	frameHeight: number,
	zoom: { width: number; height: number } | null,
): { scale: number; originX: number; originY: number } | null {
	let scale = 1;
	let originX = 0;
	let originY = 0;
	if (zoom) {
		scale = zoom.width / paneWidth;
	} else if (frameWidth > 0 && frameHeight > 0) {
		scale = Math.min(frameWidth / paneWidth, frameHeight / paneHeight);
		originX = (frameWidth - paneWidth * scale) / 2;
		originY = (frameHeight - paneHeight * scale) / 2;
	} else {
		return null;
	}
	if (!Number.isFinite(scale) || scale <= 0) return null;
	return { scale, originX, originY };
}

function detectionMarks(
	snapshot: SnapshotView | null,
	paneWidth: number,
	paneHeight: number,
	frameWidth: number,
	frameHeight: number,
	detections: Detection[],
	zoom: {
		width: number;
		height: number;
	} | null,
	bomParts: { ic: string }[] | null,
	admin: boolean,
	hoverKey: string,
): DetectionMark[] {
	// Positions are CSS pixels of the still. The viewBox matches that size,
	// so the stroke and the label font do not grow when the still is scaled.
	if (!snapshot || paneWidth < 1 || paneHeight < 1 || detections.length === 0)
		return [];
	const proj = paneProjection(
		paneWidth,
		paneHeight,
		frameWidth,
		frameHeight,
		zoom,
	);
	if (!proj) return [];
	const { scale, originX, originY } = proj;
	const imageRight = originX + paneWidth * scale;
	const imageBottom = originY + paneHeight * scale;
	const marks: DetectionMark[] = [];
	const known = bomParts ? new Set(bomParts.map((part) => part.ic)) : null;
	const ordered = [...detections].sort((a, b) => a.confidence - b.confidence);
	for (const [index, item] of ordered.entries()) {
		// Operators do not see a child that a matching rule already used.
		if (item.consumed && !admin) continue;
		const box = item.bbox;
		if (box.length < 4) continue;
		const [rawX1, rawY1, rawX2, rawY2] = box;
		if (
			![rawX1, rawY1, rawX2, rawY2].every(
				(value) => typeof value === "number" && Number.isFinite(value),
			)
		) {
			continue;
		}
		const x1 = Math.max(0, Math.min(paneWidth, rawX1));
		const y1 = Math.max(0, Math.min(paneHeight, rawY1));
		const x2 = Math.max(0, Math.min(paneWidth, rawX2));
		const y2 = Math.max(0, Math.min(paneHeight, rawY2));
		if (x2 <= x1 || y2 <= y1) continue;
		const x = originX + x1 * scale;
		const y = originY + y1 * scale;
		const w = (x2 - x1) * scale;
		const h = (y2 - y1) * scale;
		const pass = item.consumed ? undefined : item.twoPass;
		const residual = item.consumed ? null : residualStyle(item);
		const style = residual ?? (pass ? badgeStyle(pass) : null);
		const label = style?.label ?? overlayLabel(item.catalogMatch, item.ic);
		const key = `${item.slot ?? 0}:${index}:${item.ic}:${x1}:${y1}`;
		const labelW =
			Math.ceil(label.length * LABEL_FONT * 0.62) + LABEL_PAD_X * 2;
		const labelH = LABEL_FONT + LABEL_PAD_Y * 2;
		let labelX = x;
		let labelY = y - labelH;
		if (labelY < originY) labelY = y;
		if (labelX + labelW > imageRight)
			labelX = Math.max(originX, imageRight - labelW);
		if (labelY + labelH > imageBottom)
			labelY = Math.max(originY, imageBottom - labelH);
		const mismatch =
			item.consumed || item.residual === "near_miss"
				? ""
				: mismatchNote(item.metrology);
		const hover =
			!item.consumed && !mismatch && hoverKey === key
				? metrologyReadout(item.metrology)
				: "";
		const rejected =
			pass?.status === "wrong_part" || pass?.status === "unrecognized";
		// The top three stay off the still until the pointer is inside this box.
		const guesses =
			!item.consumed && rejected && hoverKey === key
				? dinoGuessLine(item.catalogMatch, pass?.candidates)
				: "";
		const note = mismatch || guesses || hover;
		const noteW = note
			? Math.ceil(note.length * LABEL_FONT * 0.62) + LABEL_PAD_X * 2
			: 0;
		const noteH = note ? LABEL_FONT + LABEL_PAD_Y * 2 : 0;
		let noteX = x;
		let noteY = y + h + 2;
		if (note && noteY + noteH > imageBottom)
			noteY = Math.max(originY, y - noteH);
		if (note && noteX + noteW > imageRight)
			noteX = Math.max(originX, imageRight - noteW);
		const avoids = [
			{
				x: item.consumed ? x : labelX,
				y: item.consumed ? y : labelY,
				w: labelW,
				h: labelH,
			},
		];
		if (note) avoids.push({ x: noteX, y: noteY, w: noteW, h: noteH });
		if (item.slot) avoids.push({ x, y, w: 14, h: 14 });
		const measured = readMetrologyResult(item.metrology);
		const outOfSpec = measured?.status === "DIMENSION_MISMATCH";
		const spans = metrologySpans(item.metrology);
		// The same spans drive the hover sizes and the out-of-spec lines.
		const dimensions = measurementArrowsVisible(
			measured?.status,
			hoverKey === key,
		)
			? layoutDimensions(
					spans.map((span) => ({
						...span,
						x1: originX + span.x1 * scale,
						y1: originY + span.y1 * scale,
						x2: originX + span.x2 * scale,
						y2: originY + span.y2 * scale,
					})),
					outOfSpec,
					avoids,
					{
						x: originX,
						y: originY,
						w: paneWidth * scale,
						h: paneHeight * scale,
					},
					1,
				)
			: [];
		const tint = item.slot ? slotColor(item.slot).stroke : "";
		marks.push({
			key,
			ic: item.ic,
			label,
			color: style?.color || tint || colorForIc(item.ic),
			slot: item.slot,
			x,
			y,
			w,
			h,
			labelX,
			labelY,
			labelW,
			labelH,
			unexpected: style
				? false
				: !item.consumed &&
					known !== null &&
					item.ic !== "" &&
					!known.has(item.ic),
			child: item.consumed === true,
			dashed: style?.dashed === true,
			labelInk: style?.labelInk ?? "#ffffff",
			note,
			noteX,
			noteY,
			noteW,
			noteH,
			noteFill: mismatch ? "#dc2626" : "#171717",
			noteKind: mismatch
				? "DIMENSION_MISMATCH"
				: hover
					? "hover"
					: guesses
						? "guesses"
						: "",
			residual: item.residual ?? "",
			spanCount: spans.length,
			rawSpanCount: rawSpanCount(item.metrology),
			measureStatus: measured?.status ?? "",
			dimensions,
		});
	}
	return marks;
}

function liveDemoLabel(box: LiveDemoBox): {
	label: string;
	color: string;
	labelInk: string;
} {
	if (box.dinoState === "done" && box.dinoMatch) {
		if (box.dinoMatch.recognized) {
			return {
				label: box.dinoMatch.label,
				color: "#10b981",
				labelInk: "#052e16",
			};
		}
		return {
			label: `${box.ic} · No Match`,
			color: "#f59e0b",
			labelInk: "#171717",
		};
	}
	return {
		label: `${box.ic} ${Math.round(box.confidence * 100)}%`,
		color: box.slot ? slotColor(box.slot).stroke : colorForIc(box.ic),
		labelInk: "#ffffff",
	};
}

function liveDemoMarks(
	liveDemo: boolean,
	snapshot: SnapshotView | null,
	paneWidth: number,
	paneHeight: number,
	frameWidth: number,
	frameHeight: number,
	boxes: LiveDemoBox[],
	zoom: { width: number; height: number } | null,
): LiveDemoMark[] {
	if (
		!liveDemo ||
		snapshot ||
		paneWidth < 1 ||
		paneHeight < 1 ||
		boxes.length === 0
	)
		return [];
	const proj = paneProjection(
		paneWidth,
		paneHeight,
		frameWidth,
		frameHeight,
		zoom,
	);
	if (!proj) return [];
	const { scale, originX, originY } = proj;
	const imageRight = originX + paneWidth * scale;
	const imageBottom = originY + paneHeight * scale;
	const marks: LiveDemoMark[] = [];
	const ordered = [...boxes].sort((a, b) => a.confidence - b.confidence);
	for (const box of ordered) {
		const [nx1, ny1, nx2, ny2] = box.bbox;
		const x1 = Math.max(0, Math.min(paneWidth, nx1 * paneWidth));
		const y1 = Math.max(0, Math.min(paneHeight, ny1 * paneHeight));
		const x2 = Math.max(0, Math.min(paneWidth, nx2 * paneWidth));
		const y2 = Math.max(0, Math.min(paneHeight, ny2 * paneHeight));
		if (x2 <= x1 || y2 <= y1) continue;
		const x = originX + x1 * scale;
		const y = originY + y1 * scale;
		const w = (x2 - x1) * scale;
		const h = (y2 - y1) * scale;
		const { label, color, labelInk } = liveDemoLabel(box);
		const labelW =
			Math.ceil(label.length * LABEL_FONT * 0.62) + LABEL_PAD_X * 2;
		const labelH = LABEL_FONT + LABEL_PAD_Y * 2;
		let labelX = x;
		let labelY = y - labelH;
		if (labelY < originY) labelY = y;
		if (labelX + labelW > imageRight)
			labelX = Math.max(originX, imageRight - labelW);
		if (labelY + labelH > imageBottom)
			labelY = Math.max(originY, imageBottom - labelH);
		marks.push({
			id: box.id,
			color,
			x,
			y,
			w,
			h,
			label,
			labelX,
			labelY,
			labelW,
			labelH,
			labelInk,
			slot: box.slot,
		});
	}
	return marks;
}

let scale: CameraScale | null = null;
let cropRoi: CropRoi | null = null;
let scaleCamera = -1;
let scaleGeneration = 0;
let measureOn = false;
let measureLine: ImageLine | null = null;
let seenView = "";

async function loadOperatorScale(cameraIndex: number) {
	const generation = ++scaleGeneration;
	try {
		const config = await invoke<{ camera?: unknown; cropRoi?: unknown }>(
			"load_local_config",
		);
		if (generation !== scaleGeneration || cameraIndex !== scaleCamera) return;
		scale = settingsForCamera(config.camera, cameraIndex).scale;
		cropRoi = readCropRoi(config.cropRoi);
	} catch {
		if (generation !== scaleGeneration || cameraIndex !== scaleCamera) return;
		scale = null;
		cropRoi = null;
	}
}

function toggleMeasure() {
	measureOn = !measureOn;
	measureLine = null;
}

function onMeasureLine(event: CustomEvent<MeasureDraw>) {
	measureLine = event.detail.line;
}

$: if (Number($operator.cameraIndex) !== scaleCamera) {
	scaleCamera = Number($operator.cameraIndex);
	measureLine = null;
	void loadOperatorScale(scaleCamera);
}

$: measureBox = measureFrameBox(
	$zoom,
	$operator.frameWidth,
	$operator.frameHeight,
	$operator.paneWidth,
	$operator.paneHeight,
);
$: measureRead = measureLine
	? measureReadout(
			lineLength(measureLine),
			$operator.paneWidth,
			scale,
			cropRoi?.w ?? 1,
		)
	: null;
$: measureLabel = measureRead ? formatReadout(measureRead) : "";
$: cameraReady =
	Boolean($operator.snapshot) ||
	($operator.livePainted && $operator.paneWidth > 0);
$: measureNote = !measureOn
	? ""
	: !cameraReady
		? "Open the camera to measure."
		: measureLabel
			? measureLabel
			: scale
				? "Draw a straight line to measure."
				: "No scale set for this camera. Draw a line to see pixels.";
$: measureWarn = measureOn && (!scale || !cameraReady);
$: viewKey = `${$operator.cameraIndex}:${$operator.snapshot?.takenAt ?? "live"}:${$operator.paneWidth}x${$operator.paneHeight}`;
$: if (viewKey !== seenView) {
	const first = seenView === "";
	seenView = viewKey;
	if (!first) measureLine = null;
}

onMount(() => {
	const channel = new BroadcastChannel(PREVIEW_CHANNEL);
	channel.onmessage = (event) => {
		const data = event.data;
		if (!data || typeof data !== "object") return;
		if ("cropRoi" in data) {
			cropRoi = readCropRoi(data.cropRoi);
			measureLine = null;
		}
		if (!("scale" in data)) return;
		if (Number(data.index) !== scaleCamera) return;
		scale = readCameraScale(data.scale);
		measureLine = null;
	};
	const onFocus = () => {
		void loadOperatorScale(scaleCamera);
	};
	window.addEventListener("focus", onFocus);
	return () => {
		channel.close();
		window.removeEventListener("focus", onFocus);
	};
});

function slotSquareClass(roi: DetectRoi | null): string {
	if (!roi) return "border-neutral-700 bg-neutral-800 text-neutral-500";
	if (roi.enabled) return "border-green-400 bg-green-500 text-neutral-950";
	return "border-red-500 bg-red-600 text-white";
}

function paintedSlots(
	slots: readonly (DetectRoi | null)[],
): { slot: number; roi: DetectRoi }[] {
	const found: { slot: number; roi: DetectRoi }[] = [];
	slots.forEach((roi, index) => {
		if (roi) found.push({ slot: index + 1, roi });
	});
	// Every saved slot is off, so the outlines stay hidden.
	if (found.length > 0 && found.every((item) => !item.roi.enabled)) return [];
	return found;
}

$: bannerParts = $operator.bom?.parts ?? [];
$: overlayBoxes = overlayDetections(
	$operator.detections,
	$operator.slotResults,
);
$: bannerCounts = detectionCounts($operator.detections);
$: extraParts =
	$operator.detectState !== "done"
		? 0
		: $operator.slotResults.length > 0
			? $operator.slotResults.reduce((max, slot) => {
					return Math.max(
						max,
						extraPartCount(bannerParts, detectionCounts(slot.detections)),
					);
				}, 0)
			: extraPartCount(bannerParts, bannerCounts);
$: wrongParts =
	$operator.detectState === "done" &&
	($operator.slotResults.length > 0
		? $operator.slotResults.some((slot) =>
				hasUnexpected(slot.detections, bannerParts),
			)
		: hasUnexpected($operator.detections, bannerParts));
$: draftSlot = slotColor($operator.detectSlot);
$: draftStyle = $operator.draftMark
	? `left:${$operator.draftMark.left}px;top:${$operator.draftMark.top}px;width:${$operator.draftMark.width}px;height:${$operator.draftMark.height}px;box-sizing:border-box;border:${
			$operator.barcodeDrawing
				? "3px dotted #fde68a"
				: `3px solid ${draftSlot.bright}`
		};background:${
			$operator.barcodeDrawing ? "rgba(253,230,138,0.2)" : draftSlot.fill
		};box-shadow:0 0 0 1px #0a0a0a;`
	: "";
$: bannerCount = (wrongParts ? 1 : 0) + (extraParts > 0 ? 1 : 0);

let hoveredKey = "";
let hoverSnapshot = "";
let loggedHover = "";
let imageHost: HTMLDivElement | undefined;

// Geometry only. This list does not read the hover key, so adding arrows does
// not move the boxes the pointer is tested against.
$: hitMarks = detectionMarks(
	$operator.snapshot,
	$operator.paneWidth,
	$operator.paneHeight,
	$operator.frameWidth,
	$operator.frameHeight,
	overlayBoxes,
	$zoom,
	$operator.bom?.parts ?? null,
	$operator.admin,
	"",
);

$: snapshotMarks = detectionMarks(
	$operator.snapshot,
	$operator.paneWidth,
	$operator.paneHeight,
	$operator.frameWidth,
	$operator.frameHeight,
	overlayBoxes,
	$zoom,
	$operator.bom?.parts ?? null,
	$operator.admin,
	$operator.detectState === "done" ? hoveredKey : "",
);

$: liveMarks = liveDemoMarks(
	$operator.liveDemo,
	$operator.snapshot,
	$operator.paneWidth,
	$operator.paneHeight,
	$operator.frameWidth,
	$operator.frameHeight,
	$operator.liveDemoBoxes,
	$zoom,
);

$: {
	const token = $operator.snapshot?.takenAt ?? "";
	if (token !== hoverSnapshot) {
		hoverSnapshot = token;
		hoveredKey = "";
	}
}

function snapshotPoint(event: PointerEvent): { x: number; y: number } | null {
	const host = imageHost;
	if (!host || !$operator.snapshot || $operator.detectState !== "done")
		return null;
	const rect = host.getBoundingClientRect();
	const viewW = $zoom ? $zoom.width : $operator.frameWidth;
	const viewH = $zoom ? $zoom.height : $operator.frameHeight;
	if (rect.width < 1 || rect.height < 1 || viewW < 1 || viewH < 1) return null;
	const x = ((event.clientX - rect.left) / rect.width) * viewW;
	const y = ((event.clientY - rect.top) / rect.height) * viewH;
	if (x < 0 || y < 0 || x > viewW || y > viewH) return null;
	return { x, y };
}

function hitKeyAt(x: number, y: number): string {
	// Later boxes are painted on top. A few pixels covers the stroke.
	const slop = 4;
	for (let index = hitMarks.length - 1; index >= 0; index -= 1) {
		const mark = hitMarks[index];
		if (mark.child) continue;
		if (
			x >= mark.x - slop &&
			x <= mark.x + mark.w + slop &&
			y >= mark.y - slop &&
			y <= mark.y + mark.h + slop
		) {
			return mark.key;
		}
	}
	return "";
}

function onSnapshotPointerMove(event: PointerEvent) {
	// The finished still owns this test. The live canvas is not a hit target.
	// Adding arrows does not change the host rectangle, so the key stays set.
	const point = snapshotPoint(event);
	if (!point) return;
	const key = hitKeyAt(point.x, point.y);
	if (key) {
		if (hoveredKey !== key) hoveredKey = key;
		return;
	}
	if (hoveredKey) hoveredKey = "";
}

function onSnapshotPointerLeave(event: PointerEvent) {
	const next = event.relatedTarget;
	if (next instanceof Node && refs.paneFrame?.contains(next)) return;
	hoveredKey = "";
}

$: hoverStatus = (() => {
	if (!$operator.snapshot || $operator.detectState !== "done") return "";
	const boxes = hitMarks.filter((mark) => !mark.child);
	const withSpans = boxes.filter((mark) => mark.spanCount > 0).length;
	if (!hoveredKey) {
		return `Hover none · ${boxes.length} boxes · ${withSpans} with spans`;
	}
	const mark = snapshotMarks.find((item) => item.key === hoveredKey);
	if (!mark) return `Hover ${hoveredKey} · box missing`;
	const status = mark.measureStatus || "no measure";
	const payload =
		mark.rawSpanCount === mark.spanCount ? "" : ` payload ${mark.rawSpanCount}`;
	return `Hover ${mark.ic || "box"} · ${status} · spans ${mark.spanCount}${payload} · arrows ${mark.dimensions.length}`;
})();

$: if (hoverStatus && hoverStatus !== loggedHover) {
	loggedHover = hoverStatus;
	console.info("[metrology-hover]", hoverStatus);
}
</script>

<section class="flex min-h-0 min-w-0 flex-col overflow-hidden border border-neutral-700 bg-black">
	<div class="flex shrink-0 items-center justify-between border-b border-neutral-800 px-3 py-1.5">
		<div class="flex min-w-0 items-center gap-2">
			<h2 class="text-[11px] font-semibold uppercase tracking-widest text-neutral-500">
				{$operator.snapshot ? "Snapshot" : "Camera"}
			</h2>
			<button
				type="button"
				class="inline-flex h-7 shrink-0 items-center border px-2 text-xs font-semibold {measureOn
					? 'border-blue-500 bg-blue-600 text-white'
					: 'border-neutral-600 bg-neutral-800 text-neutral-100'}"
				aria-pressed={measureOn}
				aria-label="Measure"
				on:click={toggleMeasure}
			>
				Measure
			</button>
			{#if measureNote}
				<p class="min-w-0 truncate text-xs {measureWarn ? 'text-amber-200' : 'text-neutral-200'}">
					{measureNote}
				</p>
			{/if}
			{#if !$operator.admin && $operator.detectRois.some((roi) => roi)}
				<div class="flex items-center gap-1" role="group" aria-label="Detect slots">
					{#each [1, 2, 3, 4] as slot (slot)}
						{@const box = $operator.detectRois[slot - 1]}
						{#if box}
							<button
								type="button"
								class="inline-flex h-6 w-6 cursor-pointer items-center justify-center border text-[11px] font-semibold {slotSquareClass(box)}"
								aria-pressed={box.enabled}
								aria-label="Slot {slot}"
								on:click={() => toggleDetectSlot(slot)}
							>
								{slot}
							</button>
						{:else}
							<span
								class="inline-flex h-6 w-6 cursor-default items-center justify-center border border-neutral-700 bg-neutral-800 text-[11px] font-semibold text-neutral-500"
								aria-hidden="true"
							>
								{slot}
							</span>
						{/if}
					{/each}
				</div>
			{/if}
		</div>
		{#if $operator.roiMessage}
			<p class="text-xs text-amber-200">{$operator.roiMessage}</p>
		{:else if $operator.snapshot}
			<div class="min-w-0 text-right">
				<p class="text-xs text-amber-200">Automatic stream is stopped</p>
				{#if hoverStatus}
					<p class="truncate font-mono text-[11px] text-neutral-100" data-hover-status>
						{hoverStatus}
					</p>
				{/if}
			</div>
		{:else if $operator.liveDemo && $operator.liveDemoMessage}
			<p class="text-xs text-amber-200">{$operator.liveDemoMessage}</p>
		{/if}
	</div>
	<div
		bind:this={refs.paneFrame}
		class="relative min-h-0 flex-1 overflow-hidden"
		on:pointermove|capture={onSnapshotPointerMove}
		on:pointerleave={onSnapshotPointerLeave}
	>
		{#if $operator.snapshot || ($operator.feedOn && $cameraFeedOn)}
			<div
				bind:this={imageHost}
				class="absolute {$zoom ? '' : 'inset-0'}"
				style={$zoom
					? `left:${$zoom.left}px;top:${$zoom.top}px;width:${$zoom.width}px;height:${$zoom.height}px;`
					: ""}
			>
				{#if $operator.feedOn && $cameraFeedOn}
					<canvas
						bind:this={refs.liveCanvas}
						class="pointer-events-none h-full w-full {$zoom ? 'object-fill' : 'object-contain'}"
						class:invisible={Boolean($operator.snapshot) || !$operator.livePainted}
						aria-label="Camera feed"
					></canvas>
					{#if !$operator.snapshot && ($operator.liveMessage || !$operator.livePainted)}
						<p class="absolute inset-0 flex items-center justify-center px-6 text-center text-sm text-neutral-300">
							{$operator.liveMessage || "Opening camera…"}
						</p>
					{/if}
				{/if}
				{#if $operator.snapshot}
					<img
						bind:this={refs.paneImage}
						src={$operator.snapshot.image}
						alt={$operator.snapshot.detected
							? `Detected parts for kit ${$operator.snapshot.kitCode}`
							: `Snapshot of kit ${$operator.snapshot.kitCode}`}
						class="pointer-events-none {$operator.feedOn && $cameraFeedOn
							? 'absolute inset-0 z-0'
							: 'relative z-0'} h-full w-full {$zoom ? 'object-fill' : 'object-contain'}"
						on:load={imageLoaded}
					/>
				{/if}
				{#if ($operator.snapshot || $cameraFeedOn) && $operator.paneWidth > 0 && $operator.paneHeight > 0}
					{@const slots = paintedSlots($operator.detectRois)}
					{#if slots.length > 0}
						<svg
							class="pointer-events-none absolute inset-0 z-10 h-full w-full"
							viewBox="0 0 {$operator.paneWidth} {$operator.paneHeight}"
							preserveAspectRatio={$zoom ? "none" : "xMidYMid meet"}
						>
							{#if slots.length === 1 && $zoom}
								{@const only = slots[0].roi}
								{@const x = only.x * $operator.paneWidth}
								{@const y = only.y * $operator.paneHeight}
								{@const w = only.w * $operator.paneWidth}
								{@const h = only.h * $operator.paneHeight}
								<rect x="0" y="0" width={$operator.paneWidth} height={y} fill="black" fill-opacity="0.45" />
								<rect
									x="0"
									y={y + h}
									width={$operator.paneWidth}
									height={$operator.paneHeight - (y + h)}
									fill="black"
									fill-opacity="0.45"
								/>
								<rect x="0" y={y} width={x} height={h} fill="black" fill-opacity="0.45" />
								<rect
									x={x + w}
									y={y}
									width={$operator.paneWidth - (x + w)}
									height={h}
									fill="black"
									fill-opacity="0.45"
								/>
							{/if}
							{#each slots as item (item.slot)}
								{@const x = item.roi.x * $operator.paneWidth}
								{@const y = item.roi.y * $operator.paneHeight}
								{@const w = item.roi.w * $operator.paneWidth}
								{@const h = item.roi.h * $operator.paneHeight}
								{@const color = slotColor(item.slot)}
								{@const active = item.slot === $operator.detectSlot}
								<rect
									x={x}
									y={y}
									width={w}
									height={h}
									fill="none"
									stroke={active ? color.bright : color.stroke}
									stroke-opacity={active ? 1 : 0.9}
									stroke-width={active ? 3 : 2}
									stroke-dasharray={active ? undefined : "6 4"}
									vector-effect="non-scaling-stroke"
								/>
								<rect x={x} y={y} width="18" height="16" fill={color.stroke} />
								<text
									x={x + 9}
									y={y + 12}
									fill="#0a0a0a"
									font-size="11"
									font-family="ui-monospace, monospace"
									font-weight="700"
									text-anchor="middle"
								>
									{item.slot}
								</text>
							{/each}
						</svg>
					{/if}
				{/if}
				{#if !$operator.snapshot && !$operator.liveDemo && !$operator.drawing && !$operator.barcodeDrawing && $cameraFeedOn && $operator.paneWidth > 0 && $operator.paneHeight > 0}
					{@const box = $barcodeOverlay}
					{#if box}
						<svg
							class="pointer-events-none absolute inset-0 z-10 h-full w-full"
							viewBox="0 0 {$operator.paneWidth} {$operator.paneHeight}"
							preserveAspectRatio="xMidYMid meet"
						>
							<rect
								x={box.x}
								y={box.y}
								width={box.width}
								height={box.height}
								fill="none"
								stroke="#67e8f9"
								stroke-width="2"
								vector-effect="non-scaling-stroke"
							/>
						</svg>
					{/if}
				{/if}
				{#if $operator.liveDemo && !$operator.snapshot && $operator.feedOn && $cameraFeedOn && $operator.paneWidth > 0 && $operator.paneHeight > 0 && liveMarks.length > 0}
					{@const viewW = $zoom ? $zoom.width : $operator.frameWidth}
					{@const viewH = $zoom ? $zoom.height : $operator.frameHeight}
					{#if viewW > 0 && viewH > 0}
						<svg
							class="pointer-events-none absolute inset-0 z-[16] h-full w-full overflow-hidden"
							style="pointer-events: none"
							data-live-demo-overlay
							viewBox="0 0 {viewW} {viewH}"
							preserveAspectRatio="none"
							overflow="hidden"
							aria-hidden="true"
						>
							{#each liveMarks as mark (mark.id)}
								<rect
									x={mark.x}
									y={mark.y}
									width={mark.w}
									height={mark.h}
									fill="none"
									stroke={mark.color}
									stroke-width={BOX_STROKE}
									pointer-events="none"
								/>
								<rect
									x={mark.labelX}
									y={mark.labelY}
									width={mark.labelW}
									height={mark.labelH}
									fill={mark.color}
									pointer-events="none"
								/>
								<text
									x={mark.labelX + LABEL_PAD_X}
									y={mark.labelY + mark.labelH / 2}
									fill={mark.labelInk}
									font-size={LABEL_FONT}
									font-family="ui-monospace, monospace"
									font-weight="600"
									dominant-baseline="central"
									pointer-events="none"
								>
									{mark.label}
								</text>
								{#if mark.slot}
									<rect
										x={mark.x}
										y={mark.y}
										width="14"
										height="14"
										fill={slotColor(mark.slot).stroke}
										pointer-events="none"
									/>
									<text
										x={mark.x + 7}
										y={mark.y + 11}
										fill="#0a0a0a"
										font-size="10"
										font-family="ui-monospace, monospace"
										font-weight="700"
										text-anchor="middle"
										pointer-events="none"
									>
										{mark.slot}
									</text>
								{/if}
							{/each}
						</svg>
					{/if}
				{/if}
				{#if $operator.snapshot && $operator.paneWidth > 0 && $operator.paneHeight > 0 && overlayBoxes.length > 0}
					{@const viewW = $zoom ? $zoom.width : $operator.frameWidth}
					{@const viewH = $zoom ? $zoom.height : $operator.frameHeight}
					{#if (snapshotMarks.length > 0 || hitMarks.length > 0) && viewW > 0 && viewH > 0}
						<svg
							class="pointer-events-none absolute inset-0 z-[16] h-full w-full overflow-hidden"
							style="pointer-events: none"
							data-detection-overlay
							viewBox="0 0 {viewW} {viewH}"
							preserveAspectRatio="none"
							overflow="hidden"
							aria-hidden="true"
						>
							{#each snapshotMarks as mark (mark.key)}
								{#if mark.child}
									<rect
										x={mark.x}
										y={mark.y}
										width={mark.w}
										height={mark.h}
										fill="none"
										stroke="#d4d4d4"
										stroke-opacity="0.55"
										stroke-width={CHILD_STROKE}
										pointer-events="none"
										data-part-role="child"
									/>
									<text
										x={mark.x + LABEL_PAD_X}
										y={mark.y + LABEL_FONT}
										fill="#d4d4d4"
										fill-opacity="0.7"
										font-size={LABEL_FONT}
										font-family="ui-monospace, monospace"
										font-weight="600"
										pointer-events="none"
										data-part-role="child"
									>
										{mark.label}
									</text>
								{:else}
									{#if mark.unexpected}
										<line
											x1={mark.x}
											y1={mark.y}
											x2={mark.x + mark.w}
											y2={mark.y + mark.h}
											stroke="#dc2626"
											stroke-width={BOX_STROKE}
											pointer-events="none"
										/>
										<line
											x1={mark.x + mark.w}
											y1={mark.y}
											x2={mark.x}
											y2={mark.y + mark.h}
											stroke="#dc2626"
											stroke-width={BOX_STROKE}
											pointer-events="none"
										/>
									{:else}
										<rect
											x={mark.x}
											y={mark.y}
											width={mark.w}
											height={mark.h}
											fill="none"
											stroke={mark.color}
											stroke-width={BOX_STROKE}
											stroke-dasharray={mark.dashed ? "8 5" : undefined}
											pointer-events="none"
											data-residual={mark.residual || undefined}
										/>
									{/if}
									<rect
										x={mark.labelX}
										y={mark.labelY}
										width={mark.labelW}
										height={mark.labelH}
										fill={mark.unexpected ? "#dc2626" : mark.color}
										pointer-events="none"
									/>
									<text
										x={mark.labelX + LABEL_PAD_X}
										y={mark.labelY + mark.labelH / 2}
										fill={mark.labelInk}
										font-size={LABEL_FONT}
										font-family="ui-monospace, monospace"
										font-weight="600"
										dominant-baseline="central"
										pointer-events="none"
									>
										{mark.label}
									</text>
									{#if mark.note}
										<rect
											x={mark.noteX}
											y={mark.noteY}
											width={mark.noteW}
											height={mark.noteH}
											fill={mark.noteFill}
											pointer-events="none"
											data-metrology={mark.noteKind}
										/>
										<text
											x={mark.noteX + LABEL_PAD_X}
											y={mark.noteY + mark.noteH / 2}
											fill="#ffffff"
											font-size={LABEL_FONT}
											font-family="ui-monospace, monospace"
											font-weight="600"
											dominant-baseline="central"
											pointer-events="none"
										>
											{mark.note}
										</text>
									{/if}
								{/if}
								<DimensionMarks marks={mark.dimensions} underlayPass />
								{#if mark.slot}
									<rect
										x={mark.x}
										y={mark.y}
										width="14"
										height="14"
										fill={slotColor(mark.slot).stroke}
										pointer-events="none"
									/>
									<text
										x={mark.x + 7}
										y={mark.y + 11}
										fill="#0a0a0a"
										font-size="10"
										font-family="ui-monospace, monospace"
										font-weight="700"
										text-anchor="middle"
										pointer-events="none"
									>
										{mark.slot}
									</text>
								{/if}
							{/each}
						</svg>
					{/if}
				{/if}
			</div>
		{:else if $operator.feedOn && $camerasMissing}
			<div
				class="absolute inset-0 flex items-center justify-center px-6 text-center text-lg font-semibold text-amber-200"
				role="status"
			>
				No cameras found
			</div>
		{:else if $operator.feedOn && !$operator.camerasReady}
			<div class="absolute inset-0 flex items-center justify-center text-lg text-neutral-400">
				Looking for cameras...
			</div>
		{:else if !$operator.feedOn}
			<div class="absolute inset-0 flex items-center justify-center text-lg text-neutral-500">
				Feed stopped
			</div>
		{/if}
		{#if $operator.liveDemo && !$operator.snapshot && $operator.feedOn && $cameraFeedOn}
			<div
				class="pointer-events-none absolute left-3 top-3 z-20 inline-flex items-center gap-2 border border-emerald-500/80 bg-neutral-950/85 px-2.5 py-1 text-xs font-semibold uppercase tracking-widest text-emerald-300"
				role="status"
			>
				<span class="h-2 w-2 shrink-0 rounded-full bg-emerald-400" aria-hidden="true"></span>
				Live
			</div>
		{/if}
		{#if $operator.snapshot}
			<div
				class="pointer-events-none absolute left-3 top-3 z-20 bg-neutral-950/80 {$zoom
					? 'px-2 py-1'
					: 'px-3 py-2'}"
			>
				<p
					class="font-mono font-semibold leading-none text-white {$zoom
						? 'text-sm'
						: 'text-3xl'}"
				>
					{$operator.snapshot.kitCode}
				</p>
				<p class="mt-1 text-neutral-300 {$zoom ? 'text-[11px]' : 'text-sm'}">
					Taken {$operator.snapshot.takenAt}
				</p>
			</div>
			{#if bannerCount > 0}
				<div class="pointer-events-none absolute inset-x-0 bottom-0 z-30 flex flex-col">
					{#if wrongParts}
						<p class="flex h-14 items-center justify-center bg-red-600 px-4 text-center text-4xl font-black leading-none text-white">
							Wrong parts detected
						</p>
					{/if}
					{#if extraParts > 0}
						<p class="flex h-14 items-center justify-center bg-amber-400 px-4 text-center text-4xl font-black leading-none text-neutral-950">
							Too many parts ({extraParts} extra)
						</p>
					{/if}
				</div>
			{/if}
			<button
				type="button"
				class="absolute right-3 z-40 inline-flex min-h-11 items-center border border-yellow-300 bg-yellow-400 px-4 text-sm font-semibold text-neutral-950 {bannerCount === 2
					? 'bottom-[7.75rem]'
					: bannerCount === 1
						? 'bottom-[4.25rem]'
						: 'bottom-3'}"
				on:click={resumeLiveFeed}
			>
				{$operator.feedOn ? "Resume live feed" : "Back to feed"}
			</button>
		{/if}
		{#if ($operator.drawing && $operator.snapshot) || ($operator.barcodeDrawing && !$operator.snapshot)}
			<div
				class="absolute inset-0 z-30 cursor-crosshair"
				on:pointerdown={onRoiPointerDown}
				on:pointermove={onRoiPointerMove}
				on:pointerup={onRoiPointerUp}
				on:pointercancel={onRoiPointerUp}
			></div>
			<p class="pointer-events-none absolute left-3 top-3 z-40 bg-neutral-950/80 px-3 py-2 text-sm text-amber-200">
				{$operator.barcodeDrawing
					? "Drag a rectangle on the camera."
					: `Drag a rectangle for slot ${$operator.detectSlot}.`}
			</p>
			{#if $operator.draftMark}
				<div class="pointer-events-none absolute z-50" style={draftStyle}></div>
			{/if}
		{/if}
		{#if $operator.detectState === "running"}
			<div
				class="pointer-events-none absolute inset-0 z-[15] bg-neutral-950/55"
				aria-hidden="true"
			></div>
			<div class="pointer-events-none absolute inset-0 z-[35] flex items-center justify-center">
				<DetectingOverlay />
			</div>
		{/if}
		{#if measureOn && measureBox}
			<div
				class="absolute z-20"
				style:left="{measureBox.left}px"
				style:top="{measureBox.top}px"
				style:width="{measureBox.width}px"
				style:height="{measureBox.height}px"
			>
				<MeasureOverlay
					active={measureOn && !$operator.drawing && !$operator.barcodeDrawing}
					imageWidth={$operator.paneWidth}
					imageHeight={$operator.paneHeight}
					line={measureLine}
					label={measureLabel}
					on:line={onMeasureLine}
				/>
			</div>
		{/if}
	</div>
</section>
