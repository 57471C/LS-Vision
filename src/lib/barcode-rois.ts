// Up to six per-slot barcode regions. Slot 1 is the trigger and full-frame
// mode ROI. Slots 2–6 fall back to slot 1 when unset and must stay inside
// their matching detection ROI.

export type BarcodeRoi = {
	x: number;
	y: number;
	width: number;
	height: number;
};

export type DetectBox = {
	x: number;
	y: number;
	w: number;
	h: number;
	enabled?: boolean;
};

export const BARCODE_SLOT_COUNT = 6;
export const BARCODE_SLOT_NUMBERS = [1, 2, 3, 4, 5, 6] as const;
export const BARCODE_TRIGGER_COLOR = "#34d399";
const SECONDARY_SLOT_STROKES = [
	"#fbbf24",
	"#22d3ee",
	"#a3e635",
	"#e879f9",
	"#fb923c",
	"#818cf8",
] as const;

export function barcodeSlotColor(slot: number): string {
	if (slot === 1) return BARCODE_TRIGGER_COLOR;
	return SECONDARY_SLOT_STROKES[slot - 1] ?? BARCODE_TRIGGER_COLOR;
}

export function emptyBarcodeRois(): (BarcodeRoi | null)[] {
	return Array.from({ length: BARCODE_SLOT_COUNT }, () => null);
}

export function parseBarcodeRoi(value: unknown): BarcodeRoi | null {
	if (!value || typeof value !== "object") return null;
	const row = value as Record<string, unknown>;
	const x = typeof row.x === "number" ? row.x : Number.NaN;
	const y = typeof row.y === "number" ? row.y : Number.NaN;
	const width = typeof row.width === "number" ? row.width : Number.NaN;
	const height = typeof row.height === "number" ? row.height : Number.NaN;
	if (![x, y, width, height].every((part) => Number.isFinite(part)))
		return null;
	if (width <= 0 || height <= 0) return null;
	return { x, y, width, height };
}

// `barcodeRois` wins when it is an array, including an array of blanks.
// Older files only have `barcodeRoi`, which is slot 1.
export function parseBarcodeRois(
	barcodeRois: unknown,
	barcodeRoi: unknown,
): (BarcodeRoi | null)[] {
	const slots = emptyBarcodeRois();
	if (Array.isArray(barcodeRois)) {
		const count = Math.min(BARCODE_SLOT_COUNT, barcodeRois.length);
		for (let index = 0; index < count; index += 1) {
			slots[index] = parseBarcodeRoi(barcodeRois[index]);
		}
		return slots;
	}
	slots[0] = parseBarcodeRoi(barcodeRoi);
	return slots;
}

export function roundBarcodeRoi(roi: BarcodeRoi): BarcodeRoi {
	const round = (value: number) => Math.round(value * 10000) / 10000;
	return {
		x: round(roi.x),
		y: round(roi.y),
		width: round(roi.width),
		height: round(roi.height),
	};
}

export function barcodeRoiForSlot(
	slots: readonly (BarcodeRoi | null)[],
	slot: number,
): BarcodeRoi | null {
	if (!Number.isInteger(slot) || slot < 1 || slot > BARCODE_SLOT_COUNT) {
		return null;
	}
	return slots[slot - 1] ?? slots[0] ?? null;
}

export function isBarcodeRoiInsideDetectRoi(
	barcode: BarcodeRoi,
	detect: DetectBox | null,
): boolean {
	if (!detect) return false;
	const eps = 1e-6;
	return (
		barcode.x >= detect.x - eps &&
		barcode.y >= detect.y - eps &&
		barcode.x + barcode.width <= detect.x + detect.w + eps &&
		barcode.y + barcode.height <= detect.y + detect.h + eps
	);
}

export function validateBarcodeRoiForSlot(
	slot: number,
	roi: BarcodeRoi,
	detectRois: readonly (DetectBox | null)[],
): string | null {
	if (!Number.isInteger(slot) || slot < 1 || slot > BARCODE_SLOT_COUNT) {
		return "Choose a slot from 1 to 6.";
	}
	if (slot === 1) return null;
	const detect = detectRois[slot - 1] ?? null;
	if (!detect) {
		return `Set detection ROI for slot ${slot} first. Barcode ROI ${slot} must be inside detection ROI ${slot}.`;
	}
	if (!isBarcodeRoiInsideDetectRoi(roi, detect)) {
		return `Barcode ROI ${slot} must be drawn entirely inside detection ROI ${slot}.`;
	}
	return null;
}

export function visibleBarcodeSlots(
	barcodeRois: readonly (BarcodeRoi | null)[],
	detectRois: readonly (DetectBox | null)[],
	options: { admin: boolean; fullFrameMode: boolean },
): { slot: number; roi: BarcodeRoi; trigger: boolean }[] {
	const slot1 = barcodeRois[0] ?? null;
	if (!options.admin && options.fullFrameMode) {
		return slot1 ? [{ slot: 1, roi: slot1, trigger: true }] : [];
	}
	const visible: { slot: number; roi: BarcodeRoi; trigger: boolean }[] = [];
	if (slot1) {
		visible.push({ slot: 1, roi: slot1, trigger: true });
	}
	for (let index = 1; index < BARCODE_SLOT_COUNT; index += 1) {
		const roi = barcodeRois[index] ?? null;
		if (!roi) continue;
		if (options.admin || detectRois[index]?.enabled === true) {
			visible.push({ slot: index + 1, roi, trigger: false });
		}
	}
	return visible;
}
