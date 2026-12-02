<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Biome 2.4 does not treat Svelte template references as uses
// biome-ignore-all lint/correctness/noUnusedImports: Biome 2.4 does not treat Svelte template references as uses

import { invoke } from "@tauri-apps/api/core";
import { onDestroy, onMount, tick } from "svelte";
import DetectionsPanel, {
	type AssignRowNote,
	type PreviewDetectionMark,
} from "$lib/camera-preview/DetectionsPanel.svelte";
import PreviewControlBar from "$lib/camera-preview/PreviewControlBar.svelte";
import PreviewModals from "$lib/camera-preview/PreviewModals.svelte";
import {
	assignActiveCamera,
	type CameraDriverType,
	type CropRoi,
	readCameraExposureGain,
	readCameraType,
	readCropRoi,
	readPylonSettings,
	readUvcSettings,
	retainCameraSettings,
	settingsForCamera,
	type UvcSettings,
} from "$lib/camera-settings";
import { catalogueMiss, readMatchThreshold } from "$lib/catalogue-capture";
import DetectingOverlay from "$lib/DetectingOverlay.svelte";
import DimensionMarks from "$lib/DimensionMarks.svelte";
import { boxesFromDetect } from "$lib/detect-labels";
import {
	type DinoMatch,
	dinoMatchLabel,
	readDinoMatches,
} from "$lib/dino-feedback";
import MeasureOverlay from "$lib/MeasureOverlay.svelte";
import {
	type CameraScale,
	formatPxMm,
	formatReadout,
	formatScale,
	type ImageLine,
	imagePoint,
	lineLength,
	type MeasureDraw,
	measureReadout,
	parseMillimetres,
	scaleFromLength,
} from "$lib/measure";
import {
	contourBounds,
	layoutDimensions,
	METROLOGY_DEFAULTS,
	metrologySpans,
	mismatchNote,
	type OverlayBox,
	readMetrology,
	readMetrologyResult,
} from "$lib/metrology";
import {
	detectFailure,
	detectionsFromBody,
	multiSlot,
	type PreviewBox,
} from "$lib/preview-detect";
import {
	defaultPreviewLayers,
	layerSquareClass,
	PREVIEW_LAYERS_KEY,
	type PreviewLayers,
	readPreviewLayers,
	serializePreviewLayers,
	togglePreviewLayer,
} from "$lib/preview-layers";
import { marqueeGesture, topMarkAt } from "$lib/preview-marquee";
import {
	formatStillStatus,
	isSupportedStillFile,
	STILL_IMAGE_ACCEPT,
} from "$lib/preview-still";
import ReferencesModal from "$lib/settings/ReferencesModal.svelte";

const PREVIEW_CHANNEL = "ls-vision-camera-preview";
const ADMIN_FLAG = "ls-vision-settings-open";
const DISPLAY_FPS = [15, 20, 25, 30];
const MIN_ZOOM = 1;
const MAX_ZOOM = 8;
const ZOOM_FACTOR = 1.1;
const OVERLAY_STROKE_PX = 1.25;
const BAR_HOT_ZONE_PX = 80;
const BAR_HIDE_DELAY_MS = 1500;

type PreviewBody = {
	status?: string;
	image?: string;
	message?: string;
	width?: number;
	height?: number;
	format?: string;
	fps?: number | null;
	warning?: string | null;
	pylonSettings?: unknown;
};

type TrainingSuggestion = {
	name?: string;
	folder?: string;
	day?: string;
};

type TrainingSave = {
	saved?: boolean;
	name?: string;
	path?: string;
	message?: string;
};

let index = 0;
let cameraChoices: number[] = [0];
let displayFps = 15;
let message = "";
let failed = false;
let status = "";
let painted = false;
let canvasFps = "";
let canvasEl: HTMLCanvasElement | undefined;
let viewportEl: HTMLDivElement | undefined;
let pageEl: HTMLDivElement | undefined;
let nameInput: HTMLInputElement | undefined;
let generation = 0;
let displayFpsPinned = false;
const paintStamps: number[] = [];

let zoom = 1;
let panX = 0;
let panY = 0;
let fitLeft = 0;
let fitTop = 0;
let fitW = 0;
let fitH = 0;
let frameW = 0;
let frameH = 0;
let spaceDown = false;
let ctrlDown = false;
let panning = false;
let panOrigin = { x: 0, y: 0, panX: 0, panY: 0 };

$: panModifier = spaceDown || ctrlDown;

let snapshotOpen = false;
let snapshotBusy = false;
let snapshotName = "";
let snapshotImage = "";
let snapshotFolder = "";
let snapshotDay = "";
let snapshotMessage = "";
let snapshotSaved = "";
let referencesOpen = false;
let referencesEpoch = 0;

type DetectMark = PreviewDetectionMark & {
	samOutline: [number, number][];
};

type Region = {
	x: number;
	y: number;
	w: number;
	h: number;
};

type Aim = {
	x: number;
	y: number;
	left: number;
	top: number;
};

const MIN_MARQUEE = 8;
const DEFAULT_PREVIEW_CONFIDENCE = 0.45;
const MIN_PREVIEW_CONFIDENCE = 0.15;
const MAX_PREVIEW_CONFIDENCE = 0.95;

const DETECT_COLORS = [
	"rgb(60, 180, 0)",
	"rgb(255, 165, 0)",
	"rgb(0, 140, 255)",
	"rgb(230, 60, 60)",
	"rgb(200, 60, 200)",
	"rgb(200, 200, 0)",
	"rgb(0, 180, 180)",
	"rgb(255, 100, 0)",
];

let lastFrame = "";
let modelReady = false;
let modelChecked = false;
let modelLoadId = 0;
let detectBusy = false;
let detectGeneration = 0;
let detectImage = "";
let detectW = 0;
let detectH = 0;
let detectMarks: DetectMark[] = [];
let detectNote = "";
let detectWarning = "";
let admin = false;
let matchThreshold = 0.7;
let captureMark: PreviewDetectionMark | null = null;
let captureIc = "";
let captureImage = "";
let captureBusy = false;
let captureNote = "";
let captureSuggestions: DinoMatch[] = [];
let captureSuggestionsBusy = false;
let captureGen = 0;
let selectedMarkIndex: number | null = null;
let boxPress: DetectMark | null = null;
let chosenIc: Record<string, string> = {};
let assignBusyIndex: number | null = null;
let assignNotes: Record<number, AssignRowNote> = {};
let assignGen = 0;
let sourceW = 0;
let sourceH = 0;
let classNames: string[] = [];
let marquee: Region | null = null;
let marqueeSource: Region | null = null;
let marqueeDraft: Region | null = null;
let marqueeIc = "";
let marqueeBusy = false;
let marqueeReady = false;
let marqueeNote = "";
let marqueeWarning = "";
let marqueeGen = 0;
let drawing = false;
let drawOrigin = { x: 0, y: 0 };

let scale: CameraScale | null = null;
let scaleLoadId = 0;
let scaleMode = false;
let scaleModal = false;
let scaleMm = "";
let scaleError = "";
let scaleSaving = false;
let scaleInput: HTMLInputElement | undefined;
let pendingScale: { pixels: number; width: number; height: number } | null =
	null;
let measureOn = false;
let measureLine: ImageLine | null = null;
let cropRoi: CropRoi | null = null;
let croiMode = false;
let croiDrawing = false;
let croiOrigin = { x: 0, y: 0 };
let croiDraft: Region | null = null;
let croiSaving = false;
let croiNotice = "";
let crosshairs = false;
let aim: Aim | null = null;
let aimClient: { x: number; y: number } | null = null;
let aimFrame = 0;
let frameEl: HTMLDivElement | undefined;
let pressMark: DetectMark | null = null;
let fullRes = false;
let fullResPinned = false;
let scaleAutoFullRes = false;
let barEl: HTMLDivElement | undefined;
let barVisible = false;
let barFocused = false;
let barTimer: ReturnType<typeof setTimeout> | null = null;
let imageInputEl: HTMLInputElement | undefined;
let loadedImage = "";
let loadedName = "";
let loadedW = 0;
let loadedH = 0;
let imageError = "";
let imageLoadId = 0;
let samAvailable = false;
let samUseSetting = METROLOGY_DEFAULTS.useSam;
let samSessionOverride: boolean | null = null;
let layers: PreviewLayers = defaultPreviewLayers();

$: samToggleEnabled = samAvailable && samUseSetting;

function syncSamLayer() {
	if (!samAvailable || !samUseSetting) {
		samSessionOverride = null;
		if (layers.sam) layers = { ...layers, sam: false };
		return;
	}
	const enabled = samSessionOverride ?? true;
	if (layers.sam !== enabled) {
		layers = { ...layers, sam: enabled };
	}
}

function toggleLayer(slot: number) {
	const next = togglePreviewLayer(layers, slot, samAvailable && samUseSetting);
	if (next === layers) return;
	if (slot === 0) samSessionOverride = next.sam;
	layers = next;
	try {
		sessionStorage.setItem(PREVIEW_LAYERS_KEY, serializePreviewLayers(next));
	} catch {
		// Session storage may be unavailable. Keep the in-memory layer state.
	}
}

async function refreshSamStatus() {
	try {
		const status = await invoke<{ loaded?: unknown }>("sam_status");
		if (closed) return;
		samAvailable = status?.loaded === true;
	} catch {
		if (closed) return;
		samAvailable = false;
	}
	syncSamLayer();
}

$: shownMarquee = marqueeDraft ?? marquee;

function formatStatus(body: PreviewBody, canvasRate: string): string {
	const width = body.width;
	const height = body.height;
	const format = body.format?.trim() ?? "";
	const size =
		typeof width === "number" &&
		typeof height === "number" &&
		width > 0 &&
		height > 0
			? `${width}×${height}`
			: "";
	const capture =
		typeof body.fps === "number" && Number.isFinite(body.fps) && body.fps > 0
			? `capture ${body.fps.toFixed(1)} fps`
			: "";
	const canvas = canvasRate ? `canvas ${canvasRate}` : "";
	return [size, format, capture, canvas]
		.filter((part) => part.length > 0)
		.join(" · ");
}

function readIndex(value: unknown): number | null {
	const next = Number(value);
	if (!Number.isInteger(next) || next < 0 || next > 32) return null;
	return next;
}

function readDisplayFps(value: unknown): number {
	const next = Number(value);
	return DISPLAY_FPS.includes(next) ? next : 15;
}

function frameMs(): number {
	return 1000 / displayFps;
}

function sleep(ms: number): Promise<void> {
	return new Promise((resolve) => {
		setTimeout(resolve, ms);
	});
}

function notePaint(now: number) {
	paintStamps.push(now);
	while (paintStamps.length > 0 && now - paintStamps[0] > 1000) {
		paintStamps.shift();
	}
	if (paintStamps.length < 2) {
		canvasFps = "";
		return;
	}
	const span = paintStamps[paintStamps.length - 1] - paintStamps[0];
	if (span < 200) {
		canvasFps = "";
		return;
	}
	canvasFps = `${(((paintStamps.length - 1) * 1000) / span).toFixed(1)} fps`;
}

function fitFrame() {
	const view = viewportEl;
	if (!view || frameW <= 0 || frameH <= 0) return;
	const viewW = view.clientWidth;
	const viewH = view.clientHeight;
	if (viewW <= 0 || viewH <= 0) return;
	const scale = Math.min(viewW / frameW, viewH / frameH);
	fitW = frameW * scale;
	fitH = frameH * scale;
	fitLeft = (viewW - fitW) / 2;
	fitTop = (viewH - fitH) / 2;
	clampPan();
	scheduleAim();
}

function clampAxis(
	pan: number,
	fit: number,
	scaled: number,
	view: number,
): number {
	if (scaled <= view) {
		const min = -fit;
		const max = view - scaled - fit;
		if (pan < min) return min;
		if (pan > max) return max;
		return pan;
	}
	const min = view - scaled - fit;
	const max = -fit;
	if (pan < min) return min;
	if (pan > max) return max;
	return pan;
}

function clampPan() {
	const view = viewportEl;
	if (!view || fitW <= 0 || fitH <= 0) return;
	if (zoom <= MIN_ZOOM + 0.0001) {
		panX = 0;
		panY = 0;
		scheduleAim();
		return;
	}
	panX = clampAxis(panX, fitLeft, fitW * zoom, view.clientWidth);
	panY = clampAxis(panY, fitTop, fitH * zoom, view.clientHeight);
	scheduleAim();
}

function resetView() {
	zoom = 1;
	panX = 0;
	panY = 0;
	spaceDown = false;
	ctrlDown = false;
	panning = false;
}

function applyZoom(next: number, clientX: number, clientY: number) {
	const view = viewportEl;
	let clamped = next;
	if (clamped < MIN_ZOOM) clamped = MIN_ZOOM;
	if (clamped > MAX_ZOOM) clamped = MAX_ZOOM;
	if (!view || fitW <= 0 || fitH <= 0) {
		zoom = clamped <= MIN_ZOOM + 0.0001 ? 1 : clamped;
		if (zoom === 1) {
			panX = 0;
			panY = 0;
		}
		return;
	}
	if (Math.abs(clamped - zoom) < 0.0001) return;
	const rect = view.getBoundingClientRect();
	const cx = clientX - rect.left;
	const cy = clientY - rect.top;
	const contentX = (cx - fitLeft - panX) / zoom;
	const contentY = (cy - fitTop - panY) / zoom;
	zoom = clamped;
	if (zoom <= MIN_ZOOM + 0.0001) {
		zoom = 1;
		panX = 0;
		panY = 0;
		scheduleAim();
		return;
	}
	panX = cx - fitLeft - contentX * zoom;
	panY = cy - fitTop - contentY * zoom;
	clampPan();
}

function zoomAt(clientX: number, clientY: number, deltaY: number) {
	if (snapshotOpen || fitW <= 0 || fitH <= 0) return;
	const factor = deltaY < 0 ? ZOOM_FACTOR : 1 / ZOOM_FACTOR;
	applyZoom(zoom * factor, clientX, clientY);
}

let focus = 50;
let focusNotice = "";
let focusStatus = "";
let focusTimer: ReturnType<typeof setTimeout> | null = null;
let focusLoadId = 0;
let focusEpoch = 0;
let focusChain: Promise<void> = Promise.resolve();
let cameraType: CameraDriverType = "uvc";
let pylonPixelFormat = "RGB8";
let exposureAbsolute = 156;
let gain = 0;
let detectConfidence = DEFAULT_PREVIEW_CONFIDENCE;
let confidencePinned = false;
let savingControls = false;
let controlNotice = "";
let controlSaved = "";
let closed = false;

function objectField(value: unknown): Record<string, unknown> {
	if (!value || typeof value !== "object" || Array.isArray(value)) return {};
	return value as Record<string, unknown>;
}

function levelFocus(value: unknown): number | null {
	if (typeof value !== "number" || !Number.isInteger(value)) return null;
	if (value < 0 || value > 100) return null;
	return value;
}

/** Null means the camera record does not set focus, so autofocus stays. */
function readStoredFocus(camera: unknown, cameraIndex: number): number | null {
	const data = objectField(camera);
	const byIndex = objectField(data.byIndex);
	const key = String(cameraIndex);
	if (Object.hasOwn(byIndex, key))
		return levelFocus(objectField(byIndex[key]).focus);
	const active = Number(data.index);
	if (Number.isInteger(active) && active === cameraIndex)
		return levelFocus(data.focus);
	return null;
}

function scheduleFocus(value: number) {
	focusEpoch += 1;
	focusLoadId += 1;
	focusStatus = "";
	if (focusTimer) clearTimeout(focusTimer);
	const cameraIndex = index;
	focusTimer = setTimeout(() => {
		focusTimer = null;
		if (closed || cameraIndex !== index) return;
		sendFocus(cameraIndex, value);
	}, 80);
}

function readPreviewConfidence(value: unknown): number {
	const raw = Number(value);
	if (!Number.isFinite(raw)) return DEFAULT_PREVIEW_CONFIDENCE;
	const clamped = Math.min(
		MAX_PREVIEW_CONFIDENCE,
		Math.max(MIN_PREVIEW_CONFIDENCE, raw),
	);
	return Math.round(clamped * 100) / 100;
}

function sendFocus(cameraIndex: number, value: number, persist = true) {
	const run = focusChain.then(async () => {
		if (closed || cameraIndex !== index || focus !== value) return;
		try {
			const body = await invoke<PreviewBody>("set_camera_focus", {
				index: cameraIndex,
				focus: value,
				persist,
			});
			if (closed || cameraIndex !== index || focus !== value) return;
			if (body.status === "fail") {
				focusNotice = body.message || "Could not set focus.";
				return;
			}
			focusNotice = "";
			if (persist) {
				const channel = new BroadcastChannel(PREVIEW_CHANNEL);
				channel.postMessage({ index: cameraIndex, focus: value });
				channel.close();
			}
		} catch (err: unknown) {
			if (closed || cameraIndex !== index || focus !== value) return;
			focusNotice = invokeMessage(err, "Could not set focus.");
		}
	});
	focusChain = run.then(
		() => undefined,
		() => undefined,
	);
}

function sendPylonControls(
	cameraIndex: number,
	exposureUs: number,
	gainDb: number,
) {
	const pixelFormat = pylonPixelFormat;
	const run = focusChain.then(async () => {
		if (
			closed ||
			cameraIndex !== index ||
			cameraType !== "pylon" ||
			exposureAbsolute !== exposureUs ||
			gain !== gainDb
		) {
			return;
		}
		try {
			const body = await invoke<PreviewBody>("apply_pylon_settings", {
				exposureTimeUs: exposureUs,
				gainDb,
				pixelFormat,
			});
			if (
				closed ||
				cameraIndex !== index ||
				exposureAbsolute !== exposureUs ||
				gain !== gainDb
			) {
				return;
			}
			if (body.status === "fail") {
				controlNotice = body.message || "Could not apply Pylon settings.";
			}
		} catch (err: unknown) {
			if (
				closed ||
				cameraIndex !== index ||
				exposureAbsolute !== exposureUs ||
				gain !== gainDb
			) {
				return;
			}
			controlNotice = invokeMessage(err, "Could not apply Pylon settings.");
		}
	});
	focusChain = run.then(
		() => undefined,
		() => undefined,
	);
}

async function importCameraSettings(cameraIndex: number) {
	const loadId = ++focusLoadId;
	const scaleToken = ++scaleLoadId;
	let nextType: CameraDriverType = "uvc";
	let stored: number | null = null;
	let uvc: UvcSettings = readUvcSettings(null);
	let savedControls = readCameraExposureGain(null, cameraIndex);
	let nextPylon = readPylonSettings(null);
	let camSettings = settingsForCamera(null, cameraIndex);
	let nextConfidence = DEFAULT_PREVIEW_CONFIDENCE;
	try {
		const config = await invoke<{
			camera?: unknown;
			confidence?: unknown;
			cropRoi?: unknown;
		}>("load_local_config");
		nextType = readCameraType(config.camera);
		camSettings = settingsForCamera(config.camera, cameraIndex);
		stored = readStoredFocus(config.camera, cameraIndex);
		uvc = readUvcSettings(config.camera);
		savedControls = readCameraExposureGain(config.camera, cameraIndex);
		nextPylon = readPylonSettings(config.camera);
		nextConfidence = readPreviewConfidence(config.confidence);
		if (!croiMode && !croiSaving) {
			cropRoi = readCropRoi(config.cropRoi);
		}
	} catch {
		stored = null;
	}
	if (closed || loadId !== focusLoadId || cameraIndex !== index) return;
	if (!displayFpsPinned && camSettings.displayFps !== displayFps) {
		displayFps = camSettings.displayFps;
		paintStamps.length = 0;
		canvasFps = "";
	}
	if (scaleToken === scaleLoadId) {
		scale = camSettings.scale;
	}
	if (!confidencePinned) {
		detectConfidence = nextConfidence;
	}
	const typeChanged = nextType !== cameraType;
	cameraType = nextType;
	if (typeChanged) fullResPinned = false;
	if (!fullResPinned) {
		const defaultFullRes = nextType === "pylon";
		if (fullRes !== defaultFullRes) {
			if (generation === 0) fullRes = defaultFullRes;
			else setFullRes(defaultFullRes, false);
		}
	}
	pylonPixelFormat = nextPylon.pixelFormat;
	controlNotice = "";
	controlSaved = "";
	focusNotice = "";
	if (nextType === "pylon") {
		exposureAbsolute = nextPylon.exposureTimeUs;
		gain = nextPylon.gainDb;
		focus = 50;
		focusStatus = "";
		sendPylonControls(cameraIndex, nextPylon.exposureTimeUs, nextPylon.gainDb);
		return;
	}
	exposureAbsolute = savedControls.exposureAbsolute;
	gain = savedControls.gain;
	if (stored !== null) {
		focus = stored;
		focusStatus = "";
		sendFocus(cameraIndex, stored, false);
	} else if (!uvc.autoFocus) {
		focus = uvc.focusAbsolute;
		focusStatus = "";
		sendFocus(cameraIndex, uvc.focusAbsolute, false);
	} else {
		focus = 50;
		focusStatus = "Autofocus";
	}
	sendExposure(cameraIndex, savedControls.exposureAbsolute);
	sendGain(cameraIndex, savedControls.gain);
}

function sendExposure(cameraIndex: number, value: number) {
	const run = focusChain.then(async () => {
		if (closed || cameraIndex !== index || exposureAbsolute !== value) return;
		try {
			const body = await invoke<PreviewBody>("set_camera_exposure", {
				index: cameraIndex,
				exposureAbsolute: value,
				persist: false,
			});
			if (closed || cameraIndex !== index || exposureAbsolute !== value) return;
			if (body.status === "fail") {
				controlNotice = body.message || "Could not set exposure.";
			}
		} catch (err: unknown) {
			if (closed || cameraIndex !== index || exposureAbsolute !== value) return;
			controlNotice = invokeMessage(err, "Could not set exposure.");
		}
	});
	focusChain = run.then(
		() => undefined,
		() => undefined,
	);
}

function sendGain(cameraIndex: number, value: number) {
	const run = focusChain.then(async () => {
		if (closed || cameraIndex !== index || gain !== value) return;
		try {
			const body = await invoke<PreviewBody>("set_camera_gain", {
				index: cameraIndex,
				gain: value,
				persist: false,
			});
			if (closed || cameraIndex !== index || gain !== value) return;
			if (body.status === "fail") {
				controlNotice = body.message || "Could not set gain.";
			}
		} catch (err: unknown) {
			if (closed || cameraIndex !== index || gain !== value) return;
			controlNotice = invokeMessage(err, "Could not set gain.");
		}
	});
	focusChain = run.then(
		() => undefined,
		() => undefined,
	);
}

function validExposureValue(raw: number): boolean {
	if (!Number.isFinite(raw)) return false;
	if (cameraType === "pylon") return raw >= 1 && raw <= 1_000_000;
	return Number.isInteger(raw) && raw >= -13 && raw <= 20_000;
}

function validGainValue(raw: number): boolean {
	if (!Number.isFinite(raw)) return false;
	if (cameraType === "pylon") return raw >= 0 && raw <= 48;
	return Number.isInteger(raw) && raw >= 0 && raw <= 255;
}

function onExposureInput(event: Event) {
	const raw = Number((event.currentTarget as HTMLInputElement).value);
	if (!validExposureValue(raw) || snapshotOpen) return;
	exposureAbsolute = raw;
	controlSaved = "";
}

function onExposureChange(event: Event) {
	const raw = Number((event.currentTarget as HTMLInputElement).value);
	if (!validExposureValue(raw) || snapshotOpen) return;
	exposureAbsolute = raw;
	controlNotice = "";
	controlSaved = "";
	if (cameraType === "pylon") sendPylonControls(index, raw, gain);
	else sendExposure(index, raw);
}

function onGainInput(event: Event) {
	const raw = Number((event.currentTarget as HTMLInputElement).value);
	if (!validGainValue(raw) || snapshotOpen) return;
	gain = raw;
	controlSaved = "";
}

function onGainChange(event: Event) {
	const raw = Number((event.currentTarget as HTMLInputElement).value);
	if (!validGainValue(raw) || snapshotOpen) return;
	gain = raw;
	controlNotice = "";
	controlSaved = "";
	if (cameraType === "pylon") sendPylonControls(index, exposureAbsolute, raw);
	else sendGain(index, raw);
}

function onConfidenceChange(event: Event) {
	const input = event.currentTarget as HTMLInputElement;
	const next = readPreviewConfidence(input.value);
	detectConfidence = next;
	confidencePinned = true;
	input.value = String(next);
}

function saveControls() {
	if (snapshotOpen || savingControls) return;
	if (!validExposureValue(exposureAbsolute)) {
		controlNotice =
			cameraType === "pylon"
				? "Exposure must be from 1 to 1000000 µs."
				: "Exposure must be from -13 to 20000.";
		return;
	}
	if (!validGainValue(gain)) {
		controlNotice =
			cameraType === "pylon"
				? "Gain must be from 0 to 48 dB."
				: "Gain must be from 0 to 255.";
		return;
	}
	const cameraIndex = index;
	const driverType = cameraType;
	const nextExposure = exposureAbsolute;
	const nextGain = gain;
	savingControls = true;
	controlNotice = "";
	controlSaved = "";
	const run = focusChain.then(async () => {
		try {
			const args =
				driverType === "pylon"
					? {
							index: cameraIndex,
							exposureTimeUs: nextExposure,
							gain: nextGain,
						}
					: {
							index: cameraIndex,
							exposureAbsolute: nextExposure,
							gain: nextGain,
						};
			const body = await invoke<PreviewBody>("save_camera_exposure_gain", args);
			if (closed) return;
			if (body.status === "fail") {
				controlNotice = body.message || "Could not save gain and exposure.";
				return;
			}
			controlSaved = "Saved.";
			if (typeof body.warning === "string" && body.warning.trim()) {
				controlNotice = body.warning.trim();
			}
			const channel = new BroadcastChannel(PREVIEW_CHANNEL);
			channel.postMessage({
				index: cameraIndex,
				exposureAbsolute: nextExposure,
				gain: nextGain,
				...(body.pylonSettings ? { pylonSettings: body.pylonSettings } : {}),
			});
			channel.close();
		} catch (err: unknown) {
			if (!closed) {
				controlNotice = invokeMessage(err, "Could not save gain and exposure.");
			}
		} finally {
			if (!closed) savingControls = false;
		}
	});
	focusChain = run.then(
		() => undefined,
		() => undefined,
	);
}

function onAutoFocus() {
	if (snapshotOpen) return;
	const cameraIndex = index;
	const previous = focus;
	const epoch = ++focusEpoch;
	focusLoadId += 1;
	if (focusTimer) {
		clearTimeout(focusTimer);
		focusTimer = null;
	}
	focus = 50;
	focusNotice = "";
	focusStatus = "";
	const run = focusChain.then(async () => {
		if (closed || cameraIndex !== index || epoch !== focusEpoch) return;
		try {
			const body = await invoke<PreviewBody>("set_camera_autofocus", {
				index: cameraIndex,
			});
			if (closed || cameraIndex !== index || epoch !== focusEpoch) return;
			if (body.status === "fail") {
				focus = previous;
				focusNotice = body.message || "Could not set autofocus.";
				return;
			}
			focus = 50;
			focusNotice = "";
			focusStatus = "Autofocus";
			const channel = new BroadcastChannel(PREVIEW_CHANNEL);
			channel.postMessage({ index: cameraIndex, focus: null });
			channel.close();
		} catch (err: unknown) {
			if (closed || cameraIndex !== index || epoch !== focusEpoch) return;
			focus = previous;
			focusNotice = invokeMessage(err, "Could not set autofocus.");
		}
	});
	focusChain = run.then(
		() => undefined,
		() => undefined,
	);
}

function onFocusInput(event: Event) {
	const raw = Number((event.currentTarget as HTMLInputElement).value);
	if (!Number.isInteger(raw) || raw < 0 || raw > 100 || snapshotOpen) return;
	focus = raw;
	scheduleFocus(raw);
}

function onWheel(event: WheelEvent) {
	if (referencesOpen || !event.ctrlKey) return;
	event.preventDefault();
	zoomAt(event.clientX, event.clientY, event.deltaY);
}

function typingTarget(event: KeyboardEvent): boolean {
	const target = event.target;
	if (!(target instanceof HTMLElement)) return false;
	const tag = target.tagName;
	return (
		tag === "INPUT" ||
		tag === "TEXTAREA" ||
		tag === "SELECT" ||
		target.isContentEditable
	);
}

function releaseSpace() {
	spaceDown = false;
	ctrlDown = false;
	panning = false;
}

function onKeyDown(event: KeyboardEvent) {
	if (referencesOpen) return;
	if (event.key === "Control") {
		ctrlDown = true;
	}
	if (event.code === "Space") {
		if (snapshotOpen || typingTarget(event)) return;
		event.preventDefault();
		spaceDown = true;
		return;
	}
	if (event.key === "Escape" && snapshotOpen) {
		event.preventDefault();
		cancelSnapshot();
		return;
	}
	if (scaleModal) {
		if (event.key === "Escape") {
			event.preventDefault();
			cancelScaleMode();
		}
		return;
	}
	if (event.key === "Escape" && scaleMode) {
		event.preventDefault();
		cancelScaleMode();
		return;
	}
	if (event.key === "Escape" && measureOn && measureLine) {
		event.preventDefault();
		measureLine = null;
		return;
	}
	if (
		event.key === "Enter" &&
		!snapshotOpen &&
		!loadedImage &&
		!typingTarget(event)
	) {
		event.preventDefault();
		void takeSnapshot();
		return;
	}
	if (
		event.key === "Escape" &&
		!snapshotOpen &&
		(drawing || marquee || marqueeDraft || marqueeNote || marqueeWarning)
	) {
		event.preventDefault();
		forgetMarquee("vector");
		return;
	}
	if (event.key === "Enter" && marqueeField(event)) {
		event.preventDefault();
		void saveMarquee();
		return;
	}
	if (event.key === "Enter" && catalogueField(event)) {
		event.preventDefault();
		void saveCatalogueCrop();
		return;
	}
	if (event.key === "Escape" && captureMark) {
		event.preventDefault();
		closeCatalogue();
		return;
	}
	if (event.key === "Escape" && croiMode && !croiSaving) {
		event.preventDefault();
		cancelCroiMode();
		return;
	}
	if (event.key === "Escape" && !snapshotOpen && detectImage) {
		event.preventDefault();
		clearDetect();
		return;
	}
	if (
		!snapshotOpen &&
		!scaleModal &&
		!captureMark &&
		!event.repeat &&
		!event.ctrlKey &&
		!event.metaKey &&
		!event.altKey &&
		!typingTarget(event) &&
		(event.key === "8" || event.key === "9" || event.key === "0")
	) {
		event.preventDefault();
		toggleLayer(Number(event.key));
		return;
	}
	// The shortcut belongs to this window. A focused text field keeps the key.
	if (event.key === "\\" && !snapshotOpen && !textTarget(event)) {
		event.preventDefault();
		void runDetect();
	}
}

function textTarget(event: KeyboardEvent): boolean {
	const target = event.target;
	if (!(target instanceof HTMLElement)) return false;
	if (target.isContentEditable) return true;
	const tag = target.tagName;
	if (tag === "TEXTAREA" || tag === "SELECT") return true;
	if (tag !== "INPUT") return false;
	const type = (target as HTMLInputElement).type;
	return type === "text" || type === "search" || type === "url" || type === "";
}

function onKeyUp(event: KeyboardEvent) {
	if (event.code === "Space") spaceDown = false;
	if (event.key === "Control") ctrlDown = false;
}

function marqueeField(event: KeyboardEvent): boolean {
	const target = event.target;
	return target instanceof HTMLInputElement && target.id === "marquee-ic";
}

function catalogueField(event: KeyboardEvent): boolean {
	const target = event.target;
	return target instanceof HTMLInputElement && target.id === "catalogue-ic";
}

function eventOnFrame(event: Event): boolean {
	const node = frameEl;
	if (!node || !(event.target instanceof Node)) return false;
	return node === event.target || node.contains(event.target);
}

function previewPoint(event: PointerEvent): { x: number; y: number } | null {
	const node = frameEl;
	if (!node || overlayW < 1 || overlayH < 1) return null;
	return imagePoint(
		event.clientX,
		event.clientY,
		node.getBoundingClientRect(),
		overlayW,
		overlayH,
	);
}

function placeAim(clientX: number, clientY: number, keepOutside: boolean) {
	if (!admin || !crosshairs || snapshotOpen || scaleModal || referencesOpen) {
		if (aim) aim = null;
		return;
	}
	const node = frameEl;
	const view = viewportEl;
	if (!node || !view || overlayW < 1 || overlayH < 1) {
		aim = null;
		return;
	}
	const rect = node.getBoundingClientRect();
	const inside =
		clientX >= rect.left &&
		clientX <= rect.right &&
		clientY >= rect.top &&
		clientY <= rect.bottom;
	if (!inside && !keepOutside) {
		if (aim) aim = null;
		return;
	}
	const point = imagePoint(clientX, clientY, rect, overlayW, overlayH);
	if (!point) {
		aim = null;
		return;
	}
	const box = view.getBoundingClientRect();
	const labelW = 220;
	const labelH = drawing && marqueeDraft ? 78 : 42;
	let left = clientX - box.left + 14;
	let top = clientY - box.top + 14;
	if (left + labelW > box.width) left = clientX - box.left - labelW - 8;
	if (top + labelH > box.height) top = clientY - box.top - labelH - 8;
	if (left < 4) left = 4;
	if (top < 4) top = 4;
	aim = { x: point.x, y: point.y, left, top };
}

function notePointer(event: PointerEvent) {
	aimClient = { x: event.clientX, y: event.clientY };
	placeAim(event.clientX, event.clientY, drawing);
}

function scheduleAim() {
	if (!aimClient || !crosshairs || !admin) return;
	if (aimFrame) cancelAnimationFrame(aimFrame);
	aimFrame = requestAnimationFrame(() => {
		aimFrame = 0;
		if (!aimClient) return;
		placeAim(aimClient.x, aimClient.y, drawing);
	});
}

function clearBarTimer() {
	if (barTimer !== null) {
		clearTimeout(barTimer);
		barTimer = null;
	}
}

function scheduleBarHide() {
	clearBarTimer();
	if (barFocused) return;
	barTimer = setTimeout(() => {
		barTimer = null;
		if (!barFocused) barVisible = false;
	}, BAR_HIDE_DELAY_MS);
}

function onWindowPointerMove(event: PointerEvent) {
	const inHotZone = window.innerHeight - event.clientY <= BAR_HOT_ZONE_PX;
	const onBar =
		barVisible && barEl
			? event.clientY >= barEl.getBoundingClientRect().top
			: false;
	if (inHotZone || onBar) {
		barVisible = true;
		scheduleBarHide();
	} else if (barVisible && !barFocused && barTimer === null) {
		scheduleBarHide();
	}
}

function onBarFocusIn() {
	barFocused = true;
	barVisible = true;
	clearBarTimer();
}

function onBarFocusOut(event: FocusEvent) {
	if (barEl?.contains(event.relatedTarget as Node | null)) return;
	barFocused = false;
	scheduleBarHide();
}

function onBarPointerDown() {
	barVisible = true;
	clearBarTimer();
}

function setFullRes(next: boolean, manual = true) {
	if (manual) {
		scaleAutoFullRes = false;
		fullResPinned = true;
	}
	if (next === fullRes) return;
	fullRes = next;
	paintStamps.length = 0;
	canvasFps = "";
	if (loadedImage) return;
	generation += 1;
	void runPreview(generation);
}

function onViewportLeave() {
	if (barVisible && !barFocused && barTimer === null) {
		scheduleBarHide();
	}
	if (drawing) return;
	aim = null;
	aimClient = null;
}

function toggleCrosshairs() {
	crosshairs = !crosshairs;
	if (!crosshairs) {
		aim = null;
		aimClient = null;
	}
}

function regionFrom(
	origin: { x: number; y: number },
	point: { x: number; y: number },
): Region {
	return {
		x: Math.min(origin.x, point.x),
		y: Math.min(origin.y, point.y),
		w: Math.abs(point.x - origin.x),
		h: Math.abs(point.y - origin.y),
	};
}

function toSource(region: Region): Region | null {
	if (detectW < 1 || detectH < 1 || sourceW < 1 || sourceH < 1) return null;
	return {
		x: (region.x * sourceW) / detectW,
		y: (region.y * sourceH) / detectH,
		w: (region.w * sourceW) / detectW,
		h: (region.h * sourceH) / detectH,
	};
}

function cancelDraft() {
	drawing = false;
	marqueeDraft = null;
	pressMark = null;
	boxPress = null;
}

function closeCatalogue() {
	captureGen += 1;
	captureMark = null;
	captureIc = "";
	captureImage = "";
	captureBusy = false;
	captureNote = "";
	captureSuggestions = [];
	captureSuggestionsBusy = false;
	boxPress = null;
}

function forgetMarquee(mode: "vector" | "frame" | "view") {
	marqueeGen += 1;
	marquee = null;
	marqueeSource = null;
	marqueeDraft = null;
	drawing = false;
	pressMark = null;
	boxPress = null;
	marqueeReady = false;
	marqueeBusy = false;
	marqueeNote = "";
	marqueeWarning = "";
	if (mode === "view") return;
	const command =
		mode === "frame" ? "release_preview_frame" : "clear_marquee_reference";
	void invoke(command).catch(() => {
		// The next detect replaces the held still.
	});
}

function selectMark(markIndex: number, toggle = true) {
	selectedMarkIndex =
		toggle && selectedMarkIndex === markIndex ? null : markIndex;
}

function onPointerDown(event: PointerEvent) {
	if (snapshotOpen || captureMark || event.button !== 0) return;
	if ((spaceDown || ctrlDown || event.ctrlKey) && zoom > 1) {
		event.preventDefault();
		panning = true;
		panOrigin = { x: event.clientX, y: event.clientY, panX, panY };
		viewportEl?.setPointerCapture(event.pointerId);
		return;
	}
	if (croiHit && !croiDrawing && eventOnFrame(event)) {
		const point = previewPoint(event);
		if (!point) return;
		event.preventDefault();
		croiDrawing = true;
		croiNotice = "";
		croiOrigin = point;
		croiDraft = { x: point.x, y: point.y, w: 0, h: 0 };
		viewportEl?.setPointerCapture(event.pointerId);
		return;
	}
	if (!marqueeHit && detectHit && eventOnFrame(event)) {
		const point = previewPoint(event);
		const mark = point ? topMarkAt(detectMarks, point.x, point.y) : null;
		if (!mark) {
			selectedMarkIndex = null;
			return;
		}
		event.preventDefault();
		boxPress = mark;
		viewportEl?.setPointerCapture(event.pointerId);
		return;
	}
	if (!marqueeHit || drawing || !eventOnFrame(event)) return;
	const point = previewPoint(event);
	if (!point) return;
	event.preventDefault();
	drawing = true;
	drawOrigin = point;
	pressMark = topMarkAt(detectMarks, point.x, point.y);
	marqueeDraft = { x: point.x, y: point.y, w: 0, h: 0 };
	viewportEl?.setPointerCapture(event.pointerId);
}

function onPointerMove(event: PointerEvent) {
	if (crosshairs) notePointer(event);
	if (panning) {
		panX = panOrigin.panX + (event.clientX - panOrigin.x);
		panY = panOrigin.panY + (event.clientY - panOrigin.y);
		clampPan();
		return;
	}
	if (croiDrawing) {
		const point = previewPoint(event);
		if (!point) return;
		croiDraft = regionFrom(croiOrigin, point);
		return;
	}
	if (!drawing) return;
	const point = previewPoint(event);
	if (!point) return;
	marqueeDraft = regionFrom(drawOrigin, point);
}

function onPointerUp(event: PointerEvent) {
	if (panning) {
		panning = false;
		return;
	}
	if (croiDrawing) {
		croiDrawing = false;
		const point = previewPoint(event);
		const draft = point ? regionFrom(croiOrigin, point) : croiDraft;
		croiDraft = null;
		if (
			!draft ||
			draft.w < MIN_MARQUEE ||
			draft.h < MIN_MARQUEE ||
			overlayW < 1 ||
			overlayH < 1
		) {
			croiNotice = "Drag a larger rectangle to set cROI.";
			return;
		}
		const round4 = (v: number) => Math.round(v * 10000) / 10000;
		const x = Math.max(0, Math.min(1, round4(draft.x / overlayW)));
		const y = Math.max(0, Math.min(1, round4(draft.y / overlayH)));
		const w = Math.max(0, Math.min(1 - x, round4(draft.w / overlayW)));
		const h = Math.max(0, Math.min(1 - y, round4(draft.h / overlayH)));
		if (w < 0.01 || h < 0.01) {
			croiNotice = "Drag a larger rectangle to set cROI.";
			return;
		}
		void saveCropRoi({ x, y, w, h });
		return;
	}
	if (boxPress && !drawing) {
		const mark = boxPress;
		boxPress = null;
		if (mark.catalogueMiss) {
			selectedMarkIndex = mark.index;
			void openCatalogueCapture(mark);
		} else {
			selectMark(mark.index, true);
		}
		return;
	}
	if (!drawing) return;
	drawing = false;
	const point = previewPoint(event);
	const draft = point ? regionFrom(drawOrigin, point) : marqueeDraft;
	const pressed = pressMark;
	marqueeDraft = null;
	pressMark = null;
	const gesture = marqueeGesture(
		draft?.w ?? 0,
		draft?.h ?? 0,
		pressed,
		MIN_MARQUEE,
	);
	if (gesture.type === "marquee" && draft) {
		void commitMarquee(draft);
		return;
	}
	if (pressed?.catalogueMiss) {
		selectedMarkIndex = pressed.index;
		void openCatalogueCapture(pressed);
		return;
	}
	if (pressed) {
		selectMark(pressed.index, true);
		return;
	}
	selectedMarkIndex = null;
}

function onPointerCancel() {
	drawing = false;
	marqueeDraft = null;
	croiDrawing = false;
	croiDraft = null;
	pressMark = null;
	boxPress = null;
	panning = false;
}

async function drawFrame(url: string): Promise<boolean> {
	const bitmap = await createImageBitmap(await (await fetch(url)).blob());
	try {
		const node = canvasEl;
		if (!node) return false;
		if (node.width !== bitmap.width || node.height !== bitmap.height) {
			node.width = bitmap.width;
			node.height = bitmap.height;
		}
		if (frameW !== bitmap.width || frameH !== bitmap.height) {
			if (frameW > 0 && frameH > 0) measureLine = null;
			frameW = bitmap.width;
			frameH = bitmap.height;
			fitFrame();
		}
		const context = node.getContext("2d", { alpha: false });
		if (!context) return false;
		context.drawImage(bitmap, 0, 0);
		painted = true;
		lastFrame = url;
		return true;
	} finally {
		bitmap.close();
	}
}

function ensureCameraChoice(cam: number) {
	if (cameraChoices.includes(cam)) return;
	cameraChoices = [...cameraChoices, cam].sort((left, right) => left - right);
}

async function loadCameraChoices() {
	try {
		const listed = await invoke<unknown>("list_cameras");
		if (closed) return;
		const found = Array.isArray(listed)
			? listed
					.map((item) => readIndex(item))
					.filter((item): item is number => item !== null)
			: [];
		if (!found.includes(index)) found.push(index);
		found.sort((left, right) => left - right);
		cameraChoices = [...new Set(found)];
	} catch {
		if (!closed) ensureCameraChoice(index);
	}
}

function onCameraSelect(event: Event) {
	const next = readIndex((event.currentTarget as HTMLSelectElement).value);
	if (next !== null) useIndex(next);
}

function useIndex(next: number) {
	if (next === index) return;
	index = next;
	ensureCameraChoice(next);
	imageLoadId += 1;
	loadedImage = "";
	loadedName = "";
	loadedW = 0;
	loadedH = 0;
	imageError = "";
	message = "";
	failed = false;
	status = "";
	painted = false;
	canvasFps = "";
	paintStamps.length = 0;
	frameW = 0;
	frameH = 0;
	lastFrame = "";
	clearDetect();
	cancelScaleMode();
	measureLine = null;
	scale = null;
	focusNotice = "";
	focusStatus = "";
	if (focusTimer) {
		clearTimeout(focusTimer);
		focusTimer = null;
	}
	fullResPinned = false;
	resetView();
	void retitle(next);
	void importCameraSettings(next);
	generation += 1;
	void runPreview(generation);
}

async function retitle(next: number) {
	if (typeof window === "undefined" || !("__TAURI_INTERNALS__" in window))
		return;
	try {
		const { getCurrentWindow } = await import("@tauri-apps/api/window");
		await getCurrentWindow().setTitle(`Camera ${next}`);
	} catch {
		// The page heading still shows the index when the window title cannot change.
	}
}

function readImageFile(file: File): Promise<string> {
	return new Promise((resolve, reject) => {
		const reader = new FileReader();
		reader.onload = () => {
			if (typeof reader.result === "string" && reader.result)
				resolve(reader.result);
			else reject(new Error("Could not read the image."));
		};
		reader.onerror = () =>
			reject(reader.error ?? new Error("Could not read the image."));
		reader.readAsDataURL(file);
	});
}

function openImagePicker() {
	if (snapshotOpen || detectBusy) return;
	imageError = "";
	if (imageInputEl) {
		imageInputEl.value = "";
		imageInputEl.click();
	}
}

function onImageFileChange(event: Event) {
	const input = event.currentTarget as HTMLInputElement;
	const file = input.files?.[0] ?? null;
	input.value = "";
	if (file) void loadStillFile(file);
}

async function loadStillFile(file: File) {
	if (!isSupportedStillFile(file.name, file.type)) {
		imageError = "Choose a JPG or PNG image.";
		return;
	}
	const token = ++imageLoadId;
	imageError = "";
	let dataUrl = "";
	let bitmap: ImageBitmap | null = null;
	try {
		dataUrl = await readImageFile(file);
		bitmap = await createImageBitmap(file);
		if (closed || token !== imageLoadId) return;
		const node = canvasEl;
		const context = node?.getContext("2d", { alpha: false });
		if (!node || !context) {
			imageError = "Could not draw that image.";
			return;
		}
		generation += 1;
		croiMode = false;
		croiDrawing = false;
		croiDraft = null;
		croiNotice = "";
		loadedImage = dataUrl;
		loadedName = file.name;
		loadedW = bitmap.width;
		loadedH = bitmap.height;
		clearDetect();
		cancelScaleMode();
		measureLine = null;
		resetView();
		if (node.width !== bitmap.width || node.height !== bitmap.height) {
			node.width = bitmap.width;
			node.height = bitmap.height;
		}
		context.fillStyle = "#000000";
		context.fillRect(0, 0, bitmap.width, bitmap.height);
		context.drawImage(bitmap, 0, 0);
		frameW = bitmap.width;
		frameH = bitmap.height;
		painted = true;
		lastFrame = dataUrl;
		failed = false;
		message = "";
		canvasFps = "";
		paintStamps.length = 0;
		status = formatStillStatus(file.name, bitmap.width, bitmap.height);
		fitFrame();
	} catch {
		if (!closed && token === imageLoadId) {
			imageError = "Could not load that image.";
		}
	} finally {
		bitmap?.close();
	}
}

function resumeCamera() {
	if (!loadedImage || snapshotOpen || detectBusy) return;
	imageLoadId += 1;
	loadedImage = "";
	loadedName = "";
	loadedW = 0;
	loadedH = 0;
	imageError = "";
	message = "";
	failed = false;
	status = "";
	painted = false;
	canvasFps = "";
	paintStamps.length = 0;
	frameW = 0;
	frameH = 0;
	lastFrame = "";
	clearDetect();
	cancelScaleMode();
	measureLine = null;
	resetView();
	generation += 1;
	void runPreview(generation);
}

async function runPreview(gen: number) {
	while (gen === generation && !loadedImage) {
		const started = performance.now();
		const current = index;
		try {
			const body = await invoke<PreviewBody>("capture_preview", {
				index: current,
				fullRes,
				ignoreCrop: croiMode,
			});
			if (gen !== generation || current !== index || loadedImage) return;
			if (body.status === "fail" || !body.image) {
				failed = true;
				status = "";
				message = body.message || "The camera did not open.";
				await sleep(400);
				continue;
			}
			const drew = await drawFrame(body.image);
			if (gen !== generation || current !== index || loadedImage) return;
			if (drew) notePaint(performance.now());
			status = formatStatus(body, canvasFps);
			message = "";
			failed = false;
		} catch (err: unknown) {
			if (gen !== generation || current !== index || loadedImage) return;
			failed = true;
			status = "";
			message =
				typeof err === "string" && err.trim()
					? err
					: "The camera did not open.";
			await sleep(400);
			continue;
		}
		const remain = frameMs() - (performance.now() - started);
		if (gen === generation && !loadedImage && remain > 0) await sleep(remain);
	}
}

async function loadInitialSettings() {
	await importCameraSettings(index);
}

function cancelScaleMode() {
	scaleMode = false;
	scaleModal = false;
	scaleMm = "";
	scaleError = "";
	scaleSaving = false;
	pendingScale = null;
	if (!measureOn) measureLine = null;
	if (scaleAutoFullRes) {
		scaleAutoFullRes = false;
		setFullRes(false, false);
	}
}

function cancelCroiMode() {
	if (!croiMode) return;
	croiMode = false;
	croiDrawing = false;
	croiDraft = null;
	croiNotice = "";
	if (!loadedImage) {
		generation += 1;
		void runPreview(generation);
	}
}

function toggleCroiMode() {
	if (croiSaving || snapshotOpen || detectBusy || loadedImage) return;
	if (croiMode) {
		cancelCroiMode();
		return;
	}
	cancelScaleMode();
	measureOn = false;
	measureLine = null;
	clearDetect();
	cancelDraft();
	croiNotice = "";
	croiDrawing = false;
	croiDraft = null;
	croiMode = true;
	resetView();
	generation += 1;
	void runPreview(generation);
}

async function saveCropRoi(next: CropRoi | null) {
	if (croiSaving) return;
	croiSaving = true;
	croiNotice = "";
	try {
		await invoke("save_local_config", { config: { cropRoi: next } });
		if (closed) return;
		cropRoi = next;
		croiMode = false;
		croiDrawing = false;
		croiDraft = null;
		clearDetect();
		resetView();
		const channel = new BroadcastChannel(PREVIEW_CHANNEL);
		channel.postMessage({ cropRoi: next });
		channel.close();
		if (!loadedImage) {
			generation += 1;
			void runPreview(generation);
		}
	} catch (err: unknown) {
		if (!closed) {
			croiNotice = invokeMessage(err, "Could not save cROI.");
		}
	} finally {
		croiSaving = false;
	}
}

function clearCropRoi() {
	if (croiSaving || snapshotOpen || detectBusy) return;
	void saveCropRoi(null);
}

function toggleScaleMode() {
	if (!admin) return;
	cancelCroiMode();
	cancelDraft();
	if (scaleMode || scaleModal) {
		cancelScaleMode();
		return;
	}
	measureOn = false;
	measureLine = null;
	scaleMode = true;
	if (!loadedImage && !fullRes) {
		scaleAutoFullRes = true;
		setFullRes(true, false);
	}
}

function toggleMeasure() {
	cancelCroiMode();
	cancelDraft();
	if (measureOn) {
		measureOn = false;
		measureLine = null;
		return;
	}
	cancelScaleMode();
	measureOn = true;
}

function onMeasureLine(event: CustomEvent<MeasureDraw>) {
	const drawn = event.detail;
	measureLine = drawn.line;
	if (!scaleMode) return;
	pendingScale = {
		pixels: lineLength(drawn.line),
		width: drawn.width,
		height: drawn.height,
	};
	scaleMm = "";
	scaleError = "";
	scaleModal = true;
	void tick().then(() => {
		scaleInput?.focus();
		scaleInput?.select();
	});
}

async function persistScale(next: CameraScale) {
	const config = await invoke<Record<string, unknown>>("load_local_config");
	const camera = config.camera;
	const active = Number(
		camera && typeof camera === "object"
			? (camera as { index?: unknown }).index
			: Number.NaN,
	);
	const settings = settingsForCamera(camera, index);
	settings.scale = next;
	if (active === index) assignActiveCamera(config, settings);
	else retainCameraSettings(config, settings);
	await invoke("save_local_config", { config });
	const saved = await invoke<{ camera?: unknown }>("load_local_config");
	const stored = settingsForCamera(saved.camera, index).scale;
	if (!stored || Math.abs(stored.mmPerPx - next.mmPerPx) > 1e-9) {
		throw new Error("The scale was not stored.");
	}
	scale = stored;
	const channel = new BroadcastChannel(PREVIEW_CHANNEL);
	channel.postMessage({ index, scale: stored });
	channel.close();
}

async function confirmScale() {
	const pending = pendingScale;
	if (!pending || scaleSaving || !admin) return;
	const millimetres = parseMillimetres(scaleMm);
	const next = millimetres
		? scaleFromLength(
				millimetres,
				pending.pixels,
				pending.width,
				pending.height,
				cropRoi?.w ?? 1,
			)
		: null;
	if (!next) {
		scaleError = "Enter a length in millimetres.";
		return;
	}
	scaleSaving = true;
	scaleError = "";
	try {
		await persistScale(next);
		scaleModal = false;
		scaleMode = false;
		pendingScale = null;
		measureLine = null;
		scaleMm = "";
		if (scaleAutoFullRes) {
			scaleAutoFullRes = false;
			setFullRes(false, false);
		}
	} catch (err: unknown) {
		scaleError = invokeMessage(err, "Could not save the scale.");
	} finally {
		scaleSaving = false;
	}
}

function closeReferences() {
	referencesOpen = false;
}

function openReferences() {
	if (snapshotOpen) return;
	cancelDraft();
	referencesEpoch += 1;
	referencesOpen = true;
}

$: activeCropW = croiMode ? 1 : (cropRoi?.w ?? 1);
$: scaleText = scale ? formatScale(scale, frameW, activeCropW) : "";
$: measureLabel = measureLine
	? formatReadout(
			measureReadout(lineLength(measureLine), frameW, scale, activeCropW),
		)
	: "";
$: lineActive =
	(scaleMode || measureOn) &&
	!scaleModal &&
	!snapshotOpen &&
	!referencesOpen &&
	!spaceDown &&
	!(ctrlDown && zoom > 1) &&
	!panning;
$: overlayW = detectImage && detectW > 0 ? detectW : frameW;
$: overlayH = detectImage && detectH > 0 ? detectH : frameH;
$: croiHit =
	croiMode &&
	painted &&
	!loadedImage &&
	!lineActive &&
	!spaceDown &&
	!(ctrlDown && zoom > 1) &&
	!panning &&
	!snapshotOpen &&
	!referencesOpen &&
	!scaleModal &&
	!captureMark &&
	!croiSaving;
// The measure layer sits on the still. This flag is the drag surface, so a
// detection box does not take the press and measuring keeps the line.
$: marqueeHit =
	admin &&
	!!detectImage &&
	!lineActive &&
	!spaceDown &&
	!(ctrlDown && zoom > 1) &&
	!panning &&
	!snapshotOpen &&
	!referencesOpen &&
	!scaleModal &&
	!captureMark;
$: detectHit =
	!!detectImage &&
	layers.yolo &&
	detectMarks.length > 0 &&
	!lineActive &&
	!spaceDown &&
	!(ctrlDown && zoom > 1) &&
	!panning &&
	!snapshotOpen &&
	!referencesOpen &&
	!scaleModal &&
	!captureMark;

function invokeMessage(err: unknown, fallback: string): string {
	return typeof err === "string" && err.trim() ? err : fallback;
}

function readNames(value: unknown): string[] {
	if (!Array.isArray(value)) return [];
	return value.filter(
		(item): item is string => typeof item === "string" && item.length > 0,
	);
}

function matchName(name: string, files: readonly string[]): string {
	const cleaned = name.trim().toLowerCase();
	if (!cleaned) return "";
	return files.find((item) => item.toLowerCase() === cleaned) ?? "";
}

// The same choice detect_image uses: the saved name when it is an ONNX file
// in the model folder, otherwise the first ONNX file.
function activeOnnx(stored: unknown, files: readonly string[]): string {
	const saved = typeof stored === "string" ? matchName(stored, files) : "";
	if (saved) return saved.toLowerCase().endsWith(".onnx") ? saved : "";
	return (
		matchName("best.onnx", files) ||
		files.find((item) => item.toLowerCase().endsWith(".onnx")) ||
		""
	);
}

function colorForIc(ic: string): string {
	const bytes = new TextEncoder().encode(ic);
	let total = 0;
	for (const byte of bytes) total += byte;
	return DETECT_COLORS[total % DETECT_COLORS.length];
}

function readDetections(rows: PreviewBox[]): DetectMark[] {
	const prefix = multiSlot(rows);
	const marks: DetectMark[] = [];
	for (const row of rows) {
		const [x1, y1, x2, y2] = row.bbox;
		const ic = prefix && row.slot !== null ? `${row.slot} ${row.ic}` : row.ic;
		marks.push({
			ic,
			classIc: row.ic,
			confidence: row.confidence,
			x: x1,
			y: y1,
			w: x2 - x1,
			h: y2 - y1,
			color: colorForIc(row.ic),
			index: row.index,
			embed: row.embed,
			sensor: [x1, y1, x2, y2],
			catalogueMiss: catalogueMiss(row.twoPass, matchThreshold),
			dinoMatches: row.dinoMatches,
			samOutline: row.samOutline,
			metrologyNote: mismatchNote(row.metrology),
			metrologyMismatch:
				readMetrologyResult(row.metrology)?.status === "DIMENSION_MISMATCH",
			spans: metrologySpans(row.metrology),
		});
	}
	marks.sort((left, right) => left.confidence - right.confidence);
	return marks;
}

function scaleMarks(
	marks: DetectMark[],
	fromW: number,
	fromH: number,
	toW: number,
	toH: number,
): DetectMark[] {
	if (fromW < 1 || fromH < 1 || toW < 1 || toH < 1) return marks;
	if (fromW === toW && fromH === toH) return marks;
	const sx = toW / fromW;
	const sy = toH / fromH;
	return marks.map((mark) => ({
		...mark,
		x: mark.x * sx,
		y: mark.y * sy,
		w: mark.w * sx,
		h: mark.h * sy,
		samOutline: mark.samOutline.map(([px, py]) => [px * sx, py * sy]),
		spans: mark.spans.map((span) => ({
			...span,
			x1: span.x1 * sx,
			y1: span.y1 * sy,
			x2: span.x2 * sx,
			y2: span.y2 * sy,
		})),
	}));
}

function metrologyAnchor(mark: DetectMark): OverlayBox {
	return (
		contourBounds(mark.samOutline) ?? {
			x: mark.x,
			y: mark.y,
			w: mark.w,
			h: mark.h,
		}
	);
}

$: previewUnit =
	fitW > 0 && detectW > 0 && zoom > 0 ? detectW / (fitW * zoom) : 1;

function previewAvoids(mark: DetectMark, unit: number): OverlayBox[] {
	const boxes: OverlayBox[] = [];
	if (layers.yolo) {
		const labelFont = 12 * unit;
		boxes.push({
			x: mark.x,
			y: mark.y,
			w: Math.max(24 * unit, mark.ic.length * labelFont * 0.65),
			h: 16 * unit,
		});
	}
	if (mark.metrologyNote) {
		const anchor = metrologyAnchor(mark);
		const noteFont = 12 * unit;
		const notePadX = 5 * unit;
		const noteH = 18 * unit;
		const noteGap = 4 * unit;
		boxes.push({
			x: anchor.x,
			y: anchor.y + anchor.h + noteGap,
			w: Math.ceil(mark.metrologyNote.length * noteFont * 0.62) + notePadX * 2,
			h: noteH,
		});
	}
	return boxes;
}

function dimensionMarks(mark: DetectMark, unit: number) {
	return layoutDimensions(
		mark.spans,
		mark.metrologyMismatch,
		previewAvoids(mark, unit),
		{ x: 0, y: 0, w: detectW, h: detectH },
		unit,
		mark.samOutline.length >= 3 ? mark.samOutline : undefined,
	);
}

function clearDetect() {
	detectGeneration += 1;
	detectBusy = false;
	detectImage = "";
	detectW = 0;
	detectH = 0;
	sourceW = 0;
	sourceH = 0;
	detectMarks = [];
	detectNote = "";
	detectWarning = "";
	selectedMarkIndex = null;
	chosenIc = {};
	assignGen += 1;
	assignBusyIndex = null;
	assignNotes = {};
	closeCatalogue();
	forgetMarquee("frame");
}

async function refreshModel() {
	const loadId = ++modelLoadId;
	try {
		const listed = await invoke<unknown>("list_vision_models");
		const config = await invoke<{
			model?: unknown;
			matchThreshold?: unknown;
			metrology?: unknown;
			cropRoi?: unknown;
		}>("load_local_config");
		if (closed || loadId !== modelLoadId) return;
		modelReady = activeOnnx(config.model, readNames(listed)).length > 0;
		matchThreshold = readMatchThreshold(config.matchThreshold);
		if (!croiMode && !croiSaving) {
			cropRoi = readCropRoi(config.cropRoi);
		}
		const nextUseSam = readMetrology(config.metrology).useSam;
		if (nextUseSam !== samUseSetting) {
			samSessionOverride = null;
			samUseSetting = nextUseSam;
		}
		syncSamLayer();
	} catch {
		if (closed || loadId !== modelLoadId) return;
		modelReady = false;
	}
	if (loadId === modelLoadId) modelChecked = true;
}

// Preview check only. The operator page still owns BoM comparison and banners.
async function runDetect() {
	if (!modelReady || detectBusy || snapshotOpen) return;
	const still = loadedImage;
	const stillW = loadedW;
	const stillH = loadedH;
	const image = still || lastFrame;
	const width = frameW;
	const height = frameH;
	if (!image || width < 1 || height < 1) {
		detectNote = "No preview frame.";
		return;
	}
	const gen = ++detectGeneration;
	const camera = index;
	const wantSam = samUseSetting && (samSessionOverride ?? true);
	detectBusy = true;
	detectNote = "";
	detectWarning = "";
	selectedMarkIndex = null;
	chosenIc = {};
	assignGen += 1;
	assignBusyIndex = null;
	assignNotes = {};
	closeCatalogue();
	forgetMarquee("vector");
	try {
		let fullW = width;
		let fullH = height;
		let body: unknown;
		if (still) {
			fullW = stillW > 0 ? stillW : width;
			fullH = stillH > 0 ? stillH : height;
			body = await invoke<unknown>("detect_image", {
				image: still,
				holdReferences: true,
				confidence: detectConfidence,
				dinoFeedback: true,
				samOutlines: wantSam,
				ignoreDetectRois: true,
			});
			if (
				closed ||
				gen !== detectGeneration ||
				camera !== index ||
				loadedImage !== still
			) {
				return;
			}
		} else {
			const snap = await invoke<PreviewBody>("capture_snapshot", {
				index: camera,
			});
			if (
				closed ||
				gen !== detectGeneration ||
				camera !== index ||
				loadedImage
			) {
				return;
			}
			if (snap.status === "fail") {
				detectImage = "";
				sourceW = 0;
				sourceH = 0;
				detectMarks = [];
				detectNote = snap.message || "No frame.";
				forgetMarquee("frame");
				return;
			}
			body = await invoke<unknown>("detect_image", {
				holdReferences: true,
				confidence: detectConfidence,
				dinoFeedback: true,
				samOutlines: wantSam,
				ignoreDetectRois: true,
			});
			if (
				closed ||
				gen !== detectGeneration ||
				camera !== index ||
				loadedImage
			) {
				return;
			}
			fullW = typeof snap.width === "number" ? snap.width : width;
			fullH = typeof snap.height === "number" ? snap.height : height;
		}
		const message = detectFailure(body);
		if (message) {
			detectImage = "";
			sourceW = 0;
			sourceH = 0;
			detectMarks = [];
			detectNote = message;
			forgetMarquee("frame");
			if (
				message === "Model is missing." ||
				message.includes("is a .pt file") ||
				message.includes("not an ONNX")
			) {
				modelReady = false;
			}
			return;
		}
		forgetMarquee("view");
		sourceW = fullW;
		sourceH = fullH;
		detectImage = image;
		detectW = width;
		detectH = height;
		detectMarks = scaleMarks(
			readDetections(detectionsFromBody(body)),
			fullW,
			fullH,
			width,
			height,
		);
		detectNote = "";
		if (!still) {
			// Label file only. The Enter dialog still saves the JPEG.
			const labelW = Math.round(fullW);
			const labelH = Math.round(fullH);
			if (labelW > 0 && labelH > 0) {
				try {
					await invoke("save_detect_labels", {
						width: labelW,
						height: labelH,
						boxes: boxesFromDetect(body),
					});
				} catch (err: unknown) {
					if (closed || gen !== detectGeneration) return;
					detectNote = invokeMessage(err, "Could not save the label file.");
				}
			} else if (!closed && gen === detectGeneration) {
				detectNote = "Could not save the label file.";
			}
		}
		if (admin && gen === detectGeneration) void loadClassNames();
	} catch (err: unknown) {
		if (closed || gen !== detectGeneration) return;
		detectImage = "";
		sourceW = 0;
		sourceH = 0;
		detectMarks = [];
		detectNote = invokeMessage(err, "Detect failed.");
		forgetMarquee("frame");
	} finally {
		if (gen === detectGeneration) detectBusy = false;
	}
}

function applyAdmin(next: boolean) {
	admin = next;
	if (!next) {
		forgetMarquee("vector");
		cancelScaleMode();
		crosshairs = false;
		aim = null;
		aimClient = null;
	} else if (detectImage) {
		void loadClassNames();
	}
	try {
		if (next) sessionStorage.setItem(ADMIN_FLAG, "1");
		else sessionStorage.removeItem(ADMIN_FLAG);
	} catch {
		// The window can still use the flag it already applied.
	}
	const url = new URL(window.location.href);
	if (next) url.searchParams.set("admin", "1");
	else url.searchParams.delete("admin");
	const nextUrl = `${url.pathname}${url.search}${url.hash}`;
	const current = `${window.location.pathname}${window.location.search}${window.location.hash}`;
	if (current !== nextUrl) history.replaceState(null, "", nextUrl);
}

function readAdmin(params: URLSearchParams): boolean {
	try {
		if (sessionStorage.getItem(ADMIN_FLAG) === "1") return true;
	} catch {
		// A blocked store still leaves the query flag.
	}
	return params.get("admin") === "1";
}

async function loadCatalogueSuggestions(
	mark: PreviewDetectionMark,
	gen: number,
) {
	try {
		const hits = await invoke<unknown>("suggest_catalogue_crop", {
			x1: mark.sensor[0],
			y1: mark.sensor[1],
			x2: mark.sensor[2],
			y2: mark.sensor[3],
			limit: 5,
		});
		if (closed || gen !== captureGen) return;
		captureSuggestions = readDinoMatches(hits);
	} catch {
		if (closed || gen !== captureGen) return;
		captureSuggestions = [];
	} finally {
		if (gen === captureGen) captureSuggestionsBusy = false;
	}
}

async function openCatalogueCapture(mark: PreviewDetectionMark) {
	if (!mark.catalogueMiss) return;
	selectedMarkIndex = mark.index;
	const gen = ++captureGen;
	captureMark = mark;
	captureIc = "";
	captureImage = "";
	captureNote = "";
	captureBusy = true;
	captureSuggestions = [];
	captureSuggestionsBusy = true;
	if (classNames.length === 0) void loadClassNames();
	void loadCatalogueSuggestions(mark, gen);
	try {
		const body = await invoke<{ image?: unknown }>("preview_catalogue_crop", {
			x1: mark.sensor[0],
			y1: mark.sensor[1],
			x2: mark.sensor[2],
			y2: mark.sensor[3],
		});
		if (closed || gen !== captureGen) return;
		captureImage = typeof body.image === "string" ? body.image : "";
		if (!captureImage) captureNote = "Could not read that crop.";
	} catch (err: unknown) {
		if (closed || gen !== captureGen) return;
		captureImage = "";
		captureNote = invokeMessage(err, "Could not read that crop.");
	} finally {
		if (gen === captureGen) captureBusy = false;
	}
}

type SaveCatalogueResult = {
	message?: unknown;
	warnings?: unknown;
};

function readSaveWarning(result: SaveCatalogueResult): string {
	if (!Array.isArray(result.warnings)) return "";
	return result.warnings
		.filter((item): item is string => typeof item === "string")
		.map((item) => item.trim())
		.filter((item) => item.length > 0)
		.join(" ");
}

async function saveCatalogueCrop() {
	const mark = captureMark;
	const ic = captureIc.trim();
	if (!mark || captureBusy || ic.length === 0 || !captureImage) return;
	const gen = captureGen;
	captureBusy = true;
	captureNote = "";
	detectWarning = "";
	try {
		const result = await invoke<SaveCatalogueResult>("save_catalogue_crop", {
			ic,
			x1: mark.sensor[0],
			y1: mark.sensor[1],
			x2: mark.sensor[2],
			y2: mark.sensor[3],
		});
		if (closed || gen !== captureGen) return;
		const message =
			typeof result.message === "string" ? result.message.trim() : "";
		const warning = readSaveWarning(result);
		closeCatalogue();
		detectNote = message || "Saved to the catalogue.";
		detectWarning = warning;
	} catch (err: unknown) {
		if (closed || gen !== captureGen) return;
		captureNote = invokeMessage(err, "Could not save the crop.");
	} finally {
		if (gen === captureGen) captureBusy = false;
	}
}

function selectedIc(mark: PreviewDetectionMark): string {
	const picked = chosenIc[String(mark.index)];
	if (picked && mark.dinoMatches.some((hit) => hit.ic === picked))
		return picked;
	return mark.dinoMatches[0]?.ic ?? "";
}

function selectedMatch(mark: PreviewDetectionMark): DinoMatch | undefined {
	const ic = selectedIc(mark);
	return mark.dinoMatches.find((hit) => hit.ic === ic);
}

function chooseMatch(markIndex: number, event: Event) {
	const value =
		event.currentTarget instanceof HTMLSelectElement
			? event.currentTarget.value
			: "";
	if (!value) return;
	selectedMarkIndex = markIndex;
	chosenIc = { ...chosenIc, [String(markIndex)]: value };
	if (markIndex in assignNotes) {
		const next = { ...assignNotes };
		delete next[markIndex];
		assignNotes = next;
	}
}

async function assignAs(mark: PreviewDetectionMark, ic: string) {
	if (assignBusyIndex !== null || ic.trim().length === 0) return;
	selectedMarkIndex = mark.index;
	const gen = ++assignGen;
	assignBusyIndex = mark.index;
	detectWarning = "";
	if (mark.index in assignNotes) {
		const next = { ...assignNotes };
		delete next[mark.index];
		assignNotes = next;
	}
	try {
		const result = await invoke<SaveCatalogueResult>("save_catalogue_crop", {
			ic,
			x1: mark.sensor[0],
			y1: mark.sensor[1],
			x2: mark.sensor[2],
			y2: mark.sensor[3],
		});
		if (closed || gen !== assignGen) return;
		const message =
			typeof result.message === "string" ? result.message.trim() : "";
		const warning = readSaveWarning(result);
		const hit = mark.dinoMatches.find((item) => item.ic === ic);
		const text = message || `Appended ${hit ? dinoMatchLabel(hit) : ic}.`;
		detectNote = text;
		detectWarning = warning;
		assignNotes = {
			...assignNotes,
			[mark.index]: { text, error: false, ...(warning ? { warning } : {}) },
		};
	} catch (err: unknown) {
		if (closed || gen !== assignGen) return;
		const errText = invokeMessage(err, "Could not save the crop.");
		detectNote = errText;
		detectWarning = "";
		assignNotes = {
			...assignNotes,
			[mark.index]: { text: errText, error: true },
		};
	} finally {
		if (gen === assignGen) assignBusyIndex = null;
	}
}

async function loadClassNames() {
	try {
		const data = await invoke<{ classes?: unknown }>("model_class_names");
		if (closed) return;
		classNames = Array.isArray(data.classes)
			? data.classes.filter(
					(item): item is string =>
						typeof item === "string" && item.trim().length > 0,
				)
			: [];
	} catch {
		if (!closed) classNames = [];
	}
}

async function commitMarquee(region: Region) {
	const source = toSource(region);
	const gen = ++marqueeGen;
	marquee = region;
	marqueeSource = source;
	marqueeDraft = null;
	marqueeReady = false;
	marqueeNote = "";
	marqueeWarning = "";
	if (!source || source.w < 1 || source.h < 1) {
		marqueeSource = null;
		marqueeNote = "Draw a larger region.";
		return;
	}
	marqueeBusy = true;
	try {
		await invoke("embed_marquee", {
			x: source.x,
			y: source.y,
			w: source.w,
			h: source.h,
		});
		if (closed || gen !== marqueeGen) return;
		marqueeReady = true;
	} catch (err: unknown) {
		if (closed || gen !== marqueeGen) return;
		marqueeReady = false;
		marqueeNote = invokeMessage(err, "Could not read that region.");
	} finally {
		if (gen === marqueeGen) marqueeBusy = false;
	}
}

async function saveMarquee() {
	const ic = marqueeIc.trim();
	const source = marqueeSource;
	if (!admin || marqueeBusy || !marqueeReady || !source || ic.length === 0) {
		return;
	}
	const gen = marqueeGen;
	marqueeBusy = true;
	marqueeNote = "";
	marqueeWarning = "";
	try {
		const result = await invoke<SaveCatalogueResult>("save_catalogue_crop", {
			ic,
			x1: source.x,
			y1: source.y,
			x2: source.x + source.w,
			y2: source.y + source.h,
		});
		if (closed || gen !== marqueeGen) return;
		marquee = null;
		marqueeSource = null;
		marqueeReady = false;
		const message =
			typeof result.message === "string" ? result.message.trim() : "";
		marqueeNote = message || "Saved to the catalogue.";
		marqueeWarning = readSaveWarning(result);
		void invoke("clear_marquee_reference").catch(() => {
			// The catalogue crop is already stored. The letterbox vector can stay.
		});
	} catch (err: unknown) {
		if (closed || gen !== marqueeGen) return;
		marqueeNote = invokeMessage(err, "Could not save the crop.");
		marqueeWarning = "";
	} finally {
		if (gen === marqueeGen) marqueeBusy = false;
	}
}

async function takeSnapshot() {
	if (snapshotOpen || snapshotBusy) return;
	snapshotBusy = true;
	snapshotSaved = "";
	snapshotMessage = "";
	try {
		const body = await invoke<PreviewBody>("capture_snapshot", { index });
		if (body.status === "fail") {
			snapshotSaved = body.message || "The camera did not open.";
			return;
		}
		if (!lastFrame) {
			snapshotSaved = "No preview frame.";
			return;
		}
		const suggestion = await invoke<TrainingSuggestion>(
			"suggest_training_filename",
		);
		snapshotImage = lastFrame;
		snapshotName = suggestion.name?.trim() || "image";
		snapshotFolder = suggestion.folder?.trim() || "";
		snapshotDay = suggestion.day?.trim() || "";
		snapshotOpen = true;
		await tick();
		nameInput?.focus();
		nameInput?.select();
	} catch (err: unknown) {
		snapshotSaved = invokeMessage(err, "Could not take a snapshot.");
	} finally {
		snapshotBusy = false;
	}
}

function cancelSnapshot() {
	snapshotOpen = false;
	snapshotImage = "";
	snapshotMessage = "";
	snapshotBusy = false;
}

async function confirmSnapshot() {
	if (!snapshotOpen || snapshotBusy || !snapshotImage) return;
	snapshotBusy = true;
	snapshotMessage = "";
	try {
		const result = await invoke<TrainingSave>("save_training_image", {
			name: snapshotName,
			image: snapshotImage,
		});
		if (!result.saved) {
			if (result.name?.trim()) snapshotName = result.name.trim();
			snapshotMessage = result.message || "That file already exists.";
			await tick();
			nameInput?.focus();
			nameInput?.select();
			return;
		}
		snapshotOpen = false;
		snapshotImage = "";
		snapshotSaved =
			result.message || `Saved ${result.name || snapshotName}.jpg`;
	} catch (err: unknown) {
		snapshotMessage = invokeMessage(err, "Could not save the image.");
	} finally {
		snapshotBusy = false;
	}
}

onMount(() => {
	const params = new URLSearchParams(window.location.search);
	const initial = readIndex(params.get("index"));
	if (initial !== null) index = initial;
	cameraChoices = [index];
	try {
		layers = readPreviewLayers(
			sessionStorage.getItem(PREVIEW_LAYERS_KEY),
			samAvailable && samUseSetting,
		);
	} catch {
		layers = defaultPreviewLayers(samAvailable && samUseSetting);
	}
	applyAdmin(readAdmin(params));
	void retitle(index);
	void loadCameraChoices();
	const channel = new BroadcastChannel(PREVIEW_CHANNEL);
	channel.onmessage = (event) => {
		if (event.data && typeof event.data.admin === "boolean") {
			applyAdmin(event.data.admin);
		}
		if (event.data && typeof event.data.useSam === "boolean") {
			samSessionOverride = null;
			samUseSetting = event.data.useSam;
			syncSamLayer();
		}
		if (event.data && "displayFps" in event.data) {
			displayFpsPinned = true;
			const next = readDisplayFps(event.data.displayFps);
			if (next !== displayFps) {
				displayFps = next;
				paintStamps.length = 0;
				canvasFps = "";
			}
		}
		const next = readIndex(event.data?.index);
		if (next !== null && next !== index) {
			useIndex(next);
		} else if (event.data?.sync === true) {
			displayFpsPinned = false;
			void importCameraSettings(index);
		}
	};
	channel.postMessage({ ready: true });
	const page = pageEl;
	page?.addEventListener("wheel", onWheel, { passive: false });
	const observer = new ResizeObserver(() => fitFrame());
	if (viewportEl) observer.observe(viewportEl);
	void refreshModel();
	void refreshSamStatus();
	void loadInitialSettings().then(() => {
		if (generation === 0 && !loadedImage) void runPreview(generation);
	});
	return () => {
		generation += 1;
		channel.close();
		observer.disconnect();
		page?.removeEventListener("wheel", onWheel);
	};
});

onDestroy(() => {
	closed = true;
	generation += 1;
	clearBarTimer();
	if (focusTimer) clearTimeout(focusTimer);
	if (aimFrame) cancelAnimationFrame(aimFrame);
	void invoke("release_preview_frame").catch(() => {
		// The window is closing. The held still can stay until the process exits.
	});
});
</script>

<svelte:head>
	<title>Camera {index}</title>
	<style>
		html {
			color-scheme: dark;
		}
	</style>
</svelte:head>

<svelte:window
	on:keydown={onKeyDown}
	on:keyup={onKeyUp}
	on:blur={releaseSpace}
	on:focus={refreshModel}
	on:pointermove={onWindowPointerMove}
/>

<div bind:this={pageEl} class="relative flex h-dvh flex-col overflow-hidden bg-neutral-950 text-neutral-100">
	<header class="flex shrink-0 flex-wrap items-center justify-between gap-x-2 gap-y-1.5 border-b border-neutral-800 bg-neutral-900 px-3 py-1.5">
		<div class="flex min-w-0 items-center gap-2">
			<select
				class="h-7 shrink-0 border border-neutral-600 bg-neutral-950 px-2 font-mono text-xs font-semibold text-neutral-100 disabled:opacity-50"
				aria-label="Camera"
				value={index}
				disabled={snapshotOpen || detectBusy}
				on:change={onCameraSelect}
			>
				{#each cameraChoices as cam (cam)}
					<option value={cam}>Camera {cam}</option>
				{/each}
			</select>
			{#if scaleText}
				<span class="truncate font-mono text-xs text-neutral-200" title={scaleText}>{scaleText}</span>
			{/if}
			{#if admin}
				<button
					type="button"
					class="inline-flex h-7 shrink-0 items-center border px-2 text-xs font-semibold disabled:opacity-50 {scaleMode
						? 'border-amber-300 bg-amber-400 text-neutral-950'
						: 'border-neutral-600 bg-neutral-800 text-neutral-100'}"
					aria-pressed={scaleMode}
					aria-label="Set scale"
					title={painted
						? "Draw a line of a known length"
						: "Wait for a preview frame"}
					disabled={!painted || snapshotOpen}
					on:click={toggleScaleMode}
				>
					{scaleMode ? "Cancel scale" : "Set scale"}
				</button>
			{/if}
		</div>
		<div class="flex flex-wrap items-center gap-1.5">
			<input
				bind:this={imageInputEl}
				type="file"
				accept={STILL_IMAGE_ACCEPT}
				class="sr-only"
				tabindex="-1"
				on:change={onImageFileChange}
			/>
			{#if loadedImage}
				<button
					type="button"
					class="inline-flex h-7 shrink-0 items-center border border-amber-300 bg-amber-400 px-2 text-xs font-semibold text-neutral-950 disabled:opacity-50"
					aria-label="Back to camera"
					title="Resume live camera feed"
					disabled={snapshotOpen || detectBusy}
					on:click={resumeCamera}
				>
					Back to camera
				</button>
			{/if}
			<button
				type="button"
				class="inline-flex h-7 shrink-0 items-center border px-2 text-xs font-semibold disabled:opacity-50 {croiMode
					? 'border-sky-400 bg-sky-500 text-neutral-950'
					: 'border-neutral-600 bg-neutral-800 text-neutral-100'}"
				aria-pressed={croiMode}
				aria-label="Set cROI"
				title={croiMode
					? "Cancel crop ROI"
					: "Draw a crop ROI on the live preview"}
				disabled={!painted || Boolean(loadedImage) || snapshotOpen || detectBusy || croiSaving}
				on:click={toggleCroiMode}
			>
				{croiMode ? "Cancel cROI" : "Set cROI"}
			</button>
			<button
				type="button"
				class="inline-flex h-7 shrink-0 items-center border border-neutral-600 bg-neutral-800 px-2 text-xs font-semibold text-neutral-100 disabled:opacity-50"
				aria-label="Clear cROI"
				title="Remove crop ROI and restore the full frame"
				disabled={!cropRoi || snapshotOpen || detectBusy || croiSaving}
				on:click={clearCropRoi}
			>
				Clear cROI
			</button>
			<button
				type="button"
				class="inline-flex h-7 shrink-0 items-center border border-neutral-600 bg-neutral-800 px-2 text-xs font-semibold text-neutral-100 disabled:opacity-50"
				aria-label="Load image"
				title="Load a JPG or PNG still into the preview"
				disabled={snapshotOpen || detectBusy}
				on:click={openImagePicker}
			>
				Load image
			</button>
			<button
				type="button"
				class="inline-flex h-7 shrink-0 items-center border px-2 text-xs font-semibold {referencesOpen
					? 'border-blue-500 bg-blue-600 text-white'
					: 'border-neutral-600 bg-neutral-800 text-neutral-100'}"
				aria-label="References"
				disabled={snapshotOpen}
				on:click={openReferences}
			>
				References
			</button>
			<button
				type="button"
				class="inline-flex h-7 shrink-0 items-center border px-2 text-xs font-semibold {measureOn
					? 'border-blue-500 bg-blue-600 text-white'
					: 'border-neutral-600 bg-neutral-800 text-neutral-100'}"
				aria-pressed={measureOn}
				aria-label="Measure"
				disabled={snapshotOpen}
				on:click={toggleMeasure}
			>
				Measure
			</button>
			{#if admin}
				<button
					type="button"
					class="inline-flex h-7 w-7 shrink-0 items-center justify-center border text-xs font-semibold {crosshairs
						? 'border-blue-500 bg-blue-600 text-white'
						: 'border-neutral-600 bg-neutral-800 text-neutral-100'}"
					aria-pressed={crosshairs}
					aria-label="Crosshairs"
					title="Crosshairs"
					disabled={snapshotOpen}
					on:click={toggleCrosshairs}
				>
					<svg
						xmlns="http://www.w3.org/2000/svg"
						viewBox="0 0 24 24"
						class="h-4 w-4"
						fill="none"
						stroke="currentColor"
						stroke-width="2"
						stroke-linecap="round"
						stroke-linejoin="round"
						aria-hidden="true"
					>
						<circle cx="12" cy="12" r="8" />
						<line x1="12" y1="2" x2="12" y2="6" />
						<line x1="12" y1="18" x2="12" y2="22" />
						<line x1="2" y1="12" x2="6" y2="12" />
						<line x1="18" y1="12" x2="22" y2="12" />
						<circle cx="12" cy="12" r="1.5" fill="currentColor" stroke="none" />
					</svg>
				</button>
			{/if}
			<span class="h-4 w-px shrink-0 bg-neutral-700" aria-hidden="true"></span>
			<div class="flex shrink-0 items-center gap-1" role="group" aria-label="Overlay layers">
				<button
					type="button"
					class="inline-flex h-6 w-6 cursor-pointer items-center justify-center border text-[11px] font-semibold {layerSquareClass(layers.yolo, true)}"
					aria-pressed={layers.yolo}
					aria-label="YOLO boxes"
					title="8: YOLO boxes"
					data-layer-toggle="8"
					on:click={() => toggleLayer(8)}
				>
					8
				</button>
				<button
					type="button"
					class="inline-flex h-6 w-6 cursor-pointer items-center justify-center border text-[11px] font-semibold {layerSquareClass(layers.metrology, true)}"
					aria-pressed={layers.metrology}
					aria-label="OpenCV metrology overlays"
					title="9: OpenCV metrology overlays"
					data-layer-toggle="9"
					on:click={() => toggleLayer(9)}
				>
					9
				</button>
				<button
					type="button"
					class="inline-flex h-6 w-6 items-center justify-center border text-[11px] font-semibold {samToggleEnabled
						? 'cursor-pointer'
						: 'cursor-not-allowed'} {layerSquareClass(layers.sam, samToggleEnabled)}"
					disabled={!samToggleEnabled}
					aria-pressed={samToggleEnabled ? layers.sam : undefined}
					aria-label={samToggleEnabled
						? "SAM mask outlines"
						: !samAvailable
							? "SAM (unavailable)"
							: "SAM (off in Settings > Capture)"}
					title={samToggleEnabled
						? "0: SAM mask outlines"
						: !samAvailable
							? "0: SAM (unavailable)"
							: "0: SAM (off in Settings > Capture)"}
					data-layer-toggle="0"
					on:click={() => toggleLayer(0)}
				>
					0
				</button>
			</div>
			<span class="h-4 w-px shrink-0 bg-neutral-700" aria-hidden="true"></span>
			<label
				class="flex shrink-0 items-center gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-300"
				for="preview-confidence"
				title="Model confidence cut-off"
			>
				Conf
				<input
					id="preview-confidence"
					type="number"
					class="h-7 w-14 border border-neutral-600 bg-neutral-950 px-1.5 font-mono text-xs font-medium normal-case tracking-normal text-neutral-100"
					min="0.15"
					max="0.95"
					step="0.05"
					value={detectConfidence}
					aria-label="Confidence cut-off"
					disabled={detectBusy || snapshotOpen}
					on:change={onConfidenceChange}
				/>
			</label>
			<button
				type="button"
				class="inline-flex h-7 shrink-0 items-center border border-blue-500 bg-blue-600 px-2.5 text-xs font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
				title={modelChecked && !modelReady ? "No model loaded." : "Detect"}
				disabled={!modelReady || detectBusy || snapshotOpen}
				on:click={runDetect}
			>
				{detectBusy ? "Detecting..." : "Detect"}
			</button>
		</div>
	</header>
	{#if croiMode}
		<p class="shrink-0 px-4 py-1 text-xs text-sky-200">
			Drag a rectangle on the live preview to set the crop ROI. Press Escape to cancel.
		</p>
	{:else if scaleMode}
		<p class="shrink-0 px-4 py-1 text-xs text-amber-200">Draw a straight line of a known length.</p>
	{:else if measureOn}
		<p class="shrink-0 px-4 py-1 text-xs {scale ? 'text-neutral-200' : 'text-amber-200'}">
			{measureLabel || (scale ? "Draw a straight line to measure." : "No scale set for this camera. Draw a line to see pixels.")}
		</p>
	{/if}
	{#if croiNotice}
		<p class="shrink-0 px-4 py-1 text-xs text-amber-200">{croiNotice}</p>
	{/if}
	{#if snapshotSaved}
		<p class="shrink-0 px-4 py-1 text-xs text-neutral-200">{snapshotSaved}</p>
	{/if}
	{#if imageError}
		<p class="shrink-0 px-4 py-1 text-xs text-amber-200">{imageError}</p>
	{/if}
	{#if modelChecked && !modelReady}
		<p class="shrink-0 px-4 py-1 text-xs text-amber-200">No model loaded.</p>
	{:else if detectNote}
		<p class="shrink-0 px-4 py-1 text-xs text-amber-200">{detectNote}</p>
	{/if}
	{#if detectWarning}
		<p class="shrink-0 px-4 py-1 text-xs text-amber-300" role="status">{detectWarning}</p>
	{/if}
	<div
		bind:this={viewportEl}
		class="relative min-h-0 flex-1 select-none overflow-hidden bg-black"
		class:cursor-crosshair={marqueeHit || croiHit}
		class:cursor-pointer={detectHit && !marqueeHit && !croiHit}
		class:cursor-grab={panModifier && zoom > 1 && !panning}
		class:cursor-grabbing={panning}
		on:pointerdown={onPointerDown}
		on:pointermove={onPointerMove}
		on:pointerup={onPointerUp}
		on:pointercancel={onPointerCancel}
		on:pointerleave={onViewportLeave}
	>
		<canvas
			bind:this={canvasEl}
			class="absolute"
			class:invisible={!painted}
			style:left="{fitLeft}px"
			style:top="{fitTop}px"
			style:width="{fitW}px"
			style:height="{fitH}px"
			style:transform="translate({panX}px, {panY}px) scale({zoom})"
			style:transform-origin="0 0"
			aria-label="Camera {index} preview"
		></canvas>
		{#if painted && frameW > 0 && frameH > 0}
			<div
				class="pointer-events-none absolute z-[3]"
				style:left="{fitLeft + panX}px"
				style:top="{fitTop + panY}px"
				style:width="{fitW * zoom}px"
				style:height="{fitH * zoom}px"
			>
				<MeasureOverlay
					active={lineActive}
					imageWidth={frameW}
					imageHeight={frameH}
					line={measureLine}
					label={measureLabel}
					strokeWidth={OVERLAY_STROKE_PX}
					on:line={onMeasureLine}
				/>
			</div>
			<div
				bind:this={frameEl}
				class="absolute z-[2] touch-none"
				class:pointer-events-none={!marqueeHit && !detectHit && !croiHit}
				class:cursor-crosshair={marqueeHit || croiHit}
				class:cursor-pointer={detectHit && !marqueeHit && !croiHit}
				style:left="{fitLeft + panX}px"
				style:top="{fitTop + panY}px"
				style:width="{fitW * zoom}px"
				style:height="{fitH * zoom}px"
				data-preview-frame
				data-marquee-hit={marqueeHit ? "true" : "false"}
				data-catalogue-hit={detectHit ? "true" : "false"}
			>
				{#if overlayW > 0 && overlayH > 0 && (croiMode || shownMarquee || (crosshairs && aim))}
					<svg
						class="pointer-events-none absolute inset-0 h-full w-full"
						viewBox="0 0 {overlayW} {overlayH}"
						preserveAspectRatio="none"
						aria-hidden="true"
					>
						{#if croiMode && croiDraft}
							<rect x="0" y="0" width={overlayW} height={croiDraft.y} fill="rgba(0, 0, 0, 0.5)" />
							<rect x="0" y={croiDraft.y + croiDraft.h} width={overlayW} height={Math.max(0, overlayH - croiDraft.y - croiDraft.h)} fill="rgba(0, 0, 0, 0.5)" />
							<rect x="0" y={croiDraft.y} width={croiDraft.x} height={croiDraft.h} fill="rgba(0, 0, 0, 0.5)" />
							<rect x={croiDraft.x + croiDraft.w} y={croiDraft.y} width={Math.max(0, overlayW - croiDraft.x - croiDraft.w)} height={croiDraft.h} fill="rgba(0, 0, 0, 0.5)" />
							<rect
								x={croiDraft.x}
								y={croiDraft.y}
								width={croiDraft.w}
								height={croiDraft.h}
								fill="none"
								stroke="#38bdf8"
								stroke-width={OVERLAY_STROKE_PX}
								stroke-dasharray="6 3"
								vector-effect="non-scaling-stroke"
								data-croi-draft
							/>
						{:else if croiMode && cropRoi}
							<rect
								x={cropRoi.x * overlayW}
								y={cropRoi.y * overlayH}
								width={cropRoi.w * overlayW}
								height={cropRoi.h * overlayH}
								fill="rgba(56, 189, 248, 0.08)"
								stroke="#38bdf8"
								stroke-width={OVERLAY_STROKE_PX}
								stroke-dasharray="6 3"
								vector-effect="non-scaling-stroke"
								data-croi-current
							/>
						{/if}
						{#if crosshairs && aim}
							<line
								x1={aim.x}
								y1="0"
								x2={aim.x}
								y2={overlayH}
								stroke="#ef4444"
								stroke-width={OVERLAY_STROKE_PX}
								vector-effect="non-scaling-stroke"
								data-crosshair="v"
							/>
							<line
								x1="0"
								y1={aim.y}
								x2={overlayW}
								y2={aim.y}
								stroke="#ef4444"
								stroke-width={OVERLAY_STROKE_PX}
								vector-effect="non-scaling-stroke"
								data-crosshair="h"
							/>
						{/if}
						{#if shownMarquee}
							<rect
								x={shownMarquee.x}
								y={shownMarquee.y}
								width={shownMarquee.w}
								height={shownMarquee.h}
								fill="rgba(250, 204, 21, 0.18)"
								stroke="#facc15"
								stroke-width={OVERLAY_STROKE_PX}
								stroke-dasharray="6 3"
								vector-effect="non-scaling-stroke"
								data-marquee
							/>
						{/if}
					</svg>
				{/if}
			</div>
		{/if}
		{#if detectImage}
			<img
				src={detectImage}
				alt=""
				class="pointer-events-none absolute"
				style:left="{fitLeft}px"
				style:top="{fitTop}px"
				style:width="{fitW}px"
				style:height="{fitH}px"
				style:transform="translate({panX}px, {panY}px) scale({zoom})"
				style:transform-origin="0 0"
			/>
			{#if layers.yolo || layers.metrology || layers.sam}
				<svg
					class="pointer-events-none absolute"
					style:left="{fitLeft + panX}px"
					style:top="{fitTop + panY}px"
					style:width="{fitW * zoom}px"
					style:height="{fitH * zoom}px"
					viewBox="0 0 {detectW} {detectH}"
					preserveAspectRatio="none"
					aria-hidden="true"
				>
					{#each detectMarks as mark, markIndex (`${markIndex}:${mark.ic}`)}
						{#if layers.sam && mark.samOutline.length >= 3}
							<polygon
								points={mark.samOutline.map(([px, py]) => `${px},${py}`).join(" ")}
								fill="none"
								stroke="#22d3ee"
								stroke-width={OVERLAY_STROKE_PX}
								stroke-linejoin="round"
								vector-effect="non-scaling-stroke"
								pointer-events="none"
								data-sam-outline={mark.ic}
							/>
						{/if}
						{#if layers.yolo}
							{#if selectedMarkIndex === mark.index}
								<rect
									x={mark.x}
									y={mark.y}
									width={mark.w}
									height={mark.h}
									fill="rgba(255, 255, 255, 0.12)"
									stroke="#ffffff"
									stroke-width={OVERLAY_STROKE_PX * 2}
									vector-effect="non-scaling-stroke"
									pointer-events="none"
								/>
							{/if}
							<rect
								x={mark.x}
								y={mark.y}
								width={mark.w}
								height={mark.h}
								fill="none"
								stroke={mark.color}
								stroke-width={OVERLAY_STROKE_PX}
								stroke-dasharray={mark.catalogueMiss ? "6 3" : "0"}
								vector-effect="non-scaling-stroke"
								pointer-events="none"
								data-detection={mark.ic}
								data-catalogue-miss={mark.catalogueMiss ? "true" : "false"}
								data-selected={selectedMarkIndex === mark.index ? "true" : "false"}
							/>
							<text
								x={mark.x}
								y={mark.y + 13 * previewUnit}
								fill={mark.color}
								font-size={12 * previewUnit}
								font-family="ui-monospace, monospace"
								font-weight="600"
								pointer-events="none"
							>
								{mark.ic}
							</text>
						{/if}
						{#if layers.metrology}
							{@const dims = dimensionMarks(mark, previewUnit)}
							{@const noteAnchor = metrologyAnchor(mark)}
							{@const noteFont = 12 * previewUnit}
							{@const notePadX = 5 * previewUnit}
							{@const noteH = 18 * previewUnit}
							{@const noteGap = 4 * previewUnit}
							{@const noteW = Math.ceil(mark.metrologyNote.length * noteFont * 0.62) + notePadX * 2}
							<DimensionMarks marks={dims} />
							{#if mark.metrologyNote}
								<rect
									x={noteAnchor.x}
									y={noteAnchor.y + noteAnchor.h + noteGap}
									width={noteW}
									height={noteH}
									fill="#dc2626"
									data-metrology="DIMENSION_MISMATCH"
								/>
								<text
									x={noteAnchor.x + notePadX}
									y={noteAnchor.y + noteAnchor.h + noteGap + noteH / 2}
									fill="#ffffff"
									font-size={noteFont}
									font-family="ui-monospace, monospace"
									font-weight="600"
									dominant-baseline="central"
								>
									{mark.metrologyNote}
								</text>
							{/if}
						{/if}
					{/each}
				</svg>
			{/if}
			<DetectionsPanel
				{detectMarks}
				{admin}
				selectedIndex={selectedMarkIndex}
				{assignBusyIndex}
				{assignNotes}
				{selectedMatch}
				{selectedIc}
				onSelectMark={selectMark}
				onChooseMatch={chooseMatch}
				onAssignAs={(mark, ic) => void assignAs(mark, ic)}
				onOpenCatalogueCapture={openCatalogueCapture}
				onClearDetect={clearDetect}
			/>
			{#if admin && (marquee || marqueeNote || marqueeWarning)}
				<div
					class="absolute right-3 top-3 z-[5] w-56 border border-neutral-700 bg-neutral-950/95 px-3 py-2"
					on:pointerdown|stopPropagation
				>
					<label
						class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400"
						for="marquee-ic"
					>
						IC
						<input
							id="marquee-ic"
							bind:value={marqueeIc}
							list="preview-class-names"
							class="border border-neutral-600 bg-neutral-950 px-2 py-1 font-mono text-sm font-medium normal-case tracking-normal text-neutral-100"
							disabled={marqueeBusy}
							autocomplete="off"
							spellcheck="false"
						/>
					</label>
					<datalist id="preview-class-names">
						{#each classNames as name, nameIndex (nameIndex)}
							<option value={name}></option>
						{/each}
					</datalist>
					<div class="mt-2 flex items-center gap-2">
						<button
							type="button"
							class="border border-blue-500 bg-blue-600 px-2 py-1 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
							aria-label="Save this region"
							disabled={marqueeBusy || !marqueeReady || marqueeIc.trim().length === 0}
							on:click={saveMarquee}
						>
							✓
						</button>
						<button
							type="button"
							class="border border-neutral-600 bg-neutral-800 px-2 py-1 text-sm font-semibold text-neutral-100"
							aria-label="Discard this region"
							on:click={() => forgetMarquee("vector")}
						>
							✕
						</button>
					</div>
					{#if marqueeBusy && !marqueeReady}
						<p class="mt-1 text-xs text-neutral-300">Reading the region...</p>
					{:else if marqueeNote}
						<p class="mt-1 text-xs text-neutral-200">{marqueeNote}</p>
					{/if}
					{#if marqueeWarning}
						<p class="mt-1 text-xs text-amber-300" role="status">{marqueeWarning}</p>
					{/if}
				</div>
			{/if}
		{/if}
		{#if failed || !painted}
			<p class="absolute inset-0 flex items-center justify-center px-6 text-center text-sm text-neutral-300">
				{message || "Opening camera…"}
			</p>
		{/if}
		{#if admin && crosshairs && aim}
			<p
				class="pointer-events-none absolute z-[6] bg-neutral-950/80 px-2 py-1 font-mono text-xs leading-5 text-neutral-100"
				style:left="{aim.left}px"
				style:top="{aim.top}px"
				data-crosshair-readout
			>
				x {formatPxMm(aim.x, overlayW, scale, activeCropW)}<br />
				y {formatPxMm(aim.y, overlayW, scale, activeCropW)}
				{#if drawing && marqueeDraft}
					<br />
					w {formatPxMm(marqueeDraft.w, overlayW, scale, activeCropW)}<br />
					h {formatPxMm(marqueeDraft.h, overlayW, scale, activeCropW)}
				{/if}
			</p>
		{/if}
		{#if detectBusy}
			<div
				class="pointer-events-none absolute inset-0 z-[3] flex items-center justify-center bg-neutral-950/55 pb-24"
			>
				<DetectingOverlay />
			</div>
		{/if}
		<PreviewControlBar
			bind:barEl
			{barVisible}
			{snapshotOpen}
			{status}
			{cameraType}
			{exposureAbsolute}
			{gain}
			{savingControls}
			{controlNotice}
			{controlSaved}
			{fullRes}
			{focus}
			{focusStatus}
			{focusNotice}
			onPointerDown={onBarPointerDown}
			onFocusIn={onBarFocusIn}
			onFocusOut={onBarFocusOut}
			onExposureInput={onExposureInput}
			onExposureChange={onExposureChange}
			onGainInput={onGainInput}
			onGainChange={onGainChange}
			onSaveControls={saveControls}
			onFullResChange={setFullRes}
			onFocusInput={onFocusInput}
			onAutoFocus={onAutoFocus}
		/>
	</div>
	<PreviewModals
		{captureMark}
		{captureImage}
		{captureBusy}
		bind:captureIc
		{captureNote}
		{captureSuggestions}
		{captureSuggestionsBusy}
		{classNames}
		onSaveCatalogueCrop={saveCatalogueCrop}
		onCloseCatalogue={closeCatalogue}
		{scaleModal}
		{pendingScale}
		bind:scaleInput
		bind:scaleMm
		{scaleSaving}
		{scaleError}
		onConfirmScale={confirmScale}
		onCancelScale={cancelScaleMode}
		{snapshotOpen}
		{snapshotFolder}
		{snapshotDay}
		bind:nameInput
		bind:snapshotName
		{snapshotBusy}
		{snapshotMessage}
		onConfirmSnapshot={confirmSnapshot}
		onCancelSnapshot={cancelSnapshot}
	/>
	{#if referencesOpen}
		<ReferencesModal
			epoch={referencesEpoch}
			on:close={closeReferences}
		/>
	{/if}
</div>
