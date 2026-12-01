export const STILL_IMAGE_ACCEPT = ".jpg,.jpeg,.png,image/jpeg,image/png";

const STILL_MIME_TYPES = new Set(["image/jpeg", "image/jpg", "image/png"]);
const STILL_EXTENSION_RE = /\.(jpe?g|png)$/i;

/** Whether a picked file is a supported still image (JPG or PNG). */
export function isSupportedStillFile(name: string, mimeType: string): boolean {
	const normalizedMime = mimeType.trim().toLowerCase();
	if (normalizedMime && normalizedMime !== "application/octet-stream") {
		return STILL_MIME_TYPES.has(normalizedMime);
	}
	return STILL_EXTENSION_RE.test(name.trim());
}

/** Status bar label for a still image loaded into the preview canvas. */
export function formatStillStatus(
	name: string,
	width: number,
	height: number,
): string {
	const label = name.trim() || "Still";
	if (
		Number.isFinite(width) &&
		Number.isFinite(height) &&
		width > 0 &&
		height > 0
	) {
		return `${label} · ${Math.round(width)}×${Math.round(height)}`;
	}
	return label;
}
