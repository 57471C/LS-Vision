export const PREVIEW_LAYERS_KEY = "ls-vision-preview-layers";

export type PreviewLayers = {
	yolo: boolean;
	metrology: boolean;
	sam: boolean;
};

export function defaultPreviewLayers(samEnabled = false): PreviewLayers {
	return {
		yolo: true,
		metrology: true,
		sam: samEnabled,
	};
}

/** Toggle layer 8 (YOLO), 9 (OpenCV metrology), or 0 (SAM when enabled in Settings > Capture). */
export function togglePreviewLayer(
	layers: PreviewLayers,
	slot: number,
	samEnabled = false,
): PreviewLayers {
	if (slot === 8) return { ...layers, yolo: !layers.yolo };
	if (slot === 9) return { ...layers, metrology: !layers.metrology };
	if (slot === 0 && samEnabled) return { ...layers, sam: !layers.sam };
	return layers;
}

/** Restore session layer visibility; SAM always follows the saved Settings > Capture checkbox. */
export function readPreviewLayers(
	raw: string | null,
	samEnabled = false,
): PreviewLayers {
	const defaults = defaultPreviewLayers(samEnabled);
	if (!raw) return defaults;
	try {
		const parsed = JSON.parse(raw) as Record<string, unknown> | null;
		if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
			return defaults;
		}
		return {
			yolo: typeof parsed.yolo === "boolean" ? parsed.yolo : defaults.yolo,
			metrology:
				typeof parsed.metrology === "boolean"
					? parsed.metrology
					: defaults.metrology,
			sam: samEnabled,
		};
	} catch {
		return defaults;
	}
}

export function serializePreviewLayers(layers: PreviewLayers): string {
	return JSON.stringify({
		yolo: layers.yolo,
		metrology: layers.metrology,
	});
}

/** Button style matching operator slot squares: green on, red off, grey reserved. */
export function layerSquareClass(enabled: boolean, available: boolean): string {
	if (!available) return "border-neutral-700 bg-neutral-800 text-neutral-500";
	if (enabled) return "border-green-400 bg-green-500 text-neutral-950";
	return "border-red-500 bg-red-600 text-white";
}
