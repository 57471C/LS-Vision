export const PREVIEW_LAYERS_KEY = "ls-vision-preview-layers";

export type PreviewLayers = {
	yolo: boolean;
	metrology: boolean;
	sam: boolean;
};

export function defaultPreviewLayers(): PreviewLayers {
	return {
		yolo: true,
		metrology: true,
		sam: false,
	};
}

/** Toggle layer 1 (YOLO), 2 (OpenCV metrology), or 3 (SAM when available). */
export function togglePreviewLayer(
	layers: PreviewLayers,
	slot: number,
	samAvailable = false,
): PreviewLayers {
	if (slot === 1) return { ...layers, yolo: !layers.yolo };
	if (slot === 2) return { ...layers, metrology: !layers.metrology };
	if (slot === 3 && samAvailable) return { ...layers, sam: !layers.sam };
	return layers;
}

/** Restore session layer visibility, falling back to defaults on missing or invalid JSON. */
export function readPreviewLayers(
	raw: string | null,
	samAvailable = false,
): PreviewLayers {
	const defaults = defaultPreviewLayers();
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
			sam:
				samAvailable && typeof parsed.sam === "boolean" ? parsed.sam : false,
		};
	} catch {
		return defaults;
	}
}

export function serializePreviewLayers(layers: PreviewLayers): string {
	return JSON.stringify({
		yolo: layers.yolo,
		metrology: layers.metrology,
		sam: layers.sam,
	});
}

/** Button style matching operator slot squares: green on, red off, grey reserved. */
export function layerSquareClass(enabled: boolean, available: boolean): string {
	if (!available) return "border-neutral-700 bg-neutral-800 text-neutral-500";
	if (enabled) return "border-green-400 bg-green-500 text-neutral-950";
	return "border-red-500 bg-red-600 text-white";
}
