<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Biome 2.4 does not treat Svelte template references as uses
// biome-ignore-all lint/correctness/noUnusedImports: Biome 2.4 does not treat Svelte template references as uses

import { flushSync, onDestroy, onMount, tick } from "svelte";
import {
	BARCODE_SLOT_COUNT,
	BARCODE_SLOT_NUMBERS,
	type BarcodeRoi,
	emptyBarcodeRois,
	parseBarcodeRois,
	validateBarcodeRoiForSlot,
} from "$lib/barcode-rois";
import ClassPicker from "$lib/ClassPicker.svelte";
import {
	activateCamera,
	assignActiveCamera,
	type CameraDriverType,
	type CameraSettings,
	defaultPylonSettings,
	type PylonSettings,
	readCameraType,
	readDisplayFps,
	readPylonSettings,
	rememberActiveCamera,
	retainCameraSettings,
	settingsForCamera,
} from "$lib/camera-settings";
import {
	DETECT_SLOT_COUNT,
	DETECT_SLOT_NUMBERS,
	type DetectRoi,
	emptyDetectRois,
	parseDetectRoi,
	parseDetectRois,
	withSlotEnabled,
} from "$lib/detect-rois";
import {
	clampDinoTopN,
	DINO_TOP_DEFAULT,
	DINO_TOP_MAX,
	DINO_TOP_MIN,
} from "$lib/dino-feedback";
import { metrologyDocument, readMetrology } from "$lib/metrology";
import { readMotionDelayMs } from "$lib/operator/motion-delay";
import {
	PART_LABEL_LIMIT,
	PART_RULE_LIMIT,
	type PartCondition,
	type PartRule,
	parsePartRules,
} from "$lib/part-composition";
import CatalogueImportModals, {
	type CropClassPrompt,
	type CropLimitAction,
} from "$lib/settings/CatalogueImportModals.svelte";
import DatabaseSection, {
	type AuthMode,
	type BomSource,
	type MssqlFields,
} from "$lib/settings/DatabaseSection.svelte";
import MarkerModelsModal, {
	type MarkerModelItem,
} from "$lib/settings/MarkerModelsModal.svelte";
import ReferencesModal from "$lib/settings/ReferencesModal.svelte";

const DEV_PASSWORD = "admin";
const DEFAULT_DESCRIPTION_PATH = "/VisionAppApi/ListInventoryDescription";
const UNLOCK_KEY = "ls-vision-settings-open";
const SECTION_KEY = "ls-vision-settings-section";
const DEFAULT_SQL_DRIVER = "ODBC Driver 18 for SQL Server";

type SettingsSection = "camera" | "capture" | "training" | "parts" | "database";

const sectionOn =
	"flex w-full flex-col items-center gap-1 border border-blue-500 bg-neutral-800 px-1 py-2 text-[10px] font-semibold uppercase tracking-wide text-neutral-100";
const sectionOff =
	"flex w-full flex-col items-center gap-1 border border-transparent px-1 py-2 text-[10px] font-semibold uppercase tracking-wide text-neutral-500 hover:border-neutral-700 hover:bg-neutral-800 hover:text-neutral-100";

let unlocked = storedUnlocked();
let section: SettingsSection = storedSection();
let password = "";
let gateMessage = "";
let source: BomSource = "json";
let auth: AuthMode = "windows";
let mssql: MssqlFields = { server: "", database: "", user: "" };
let mssqlPassword = "";
let apiBaseUrl = "";
let apiPath = "";
let apiKey = "";
let apiDescriptionPath = DEFAULT_DESCRIPTION_PATH;
let resultsPath = "";
let notice = "";
let saving = false;
let erpName = "";
let erpUrl = "";
let erpNotice = "";
let savingErp = false;
let scanSeconds = 8;
let barcodeScanDisabled = false;
let mixedKits = false;
let motionDelayMs = 400;
let scanNotice = "";
let savingScan = false;
let testMode = false;
let skipResultSave = true;
let testNotice = "";
let savingTest = false;
let metrologyOn = false;
let metrologyMargin = 5;
let metrologyMode: "otsu" | "fixed" = "otsu";
let metrologyFixed = 128;
let metrologyMinArea = 200;
let metrologyLengthTol = 1.5;
let metrologyDiameterTol = 0.8;
let metrologyUseSam = true;
let metrologySamThreshold = 0;
let metrologySamEpsilon = 0.004;
let samAvailable = false;
let metrologyNotice = "";
let savingMetrology = false;
let roi: DetectRoi | null = null;
let roiSlot = "";
let roiSlots: (DetectRoi | null)[] = emptyDetectRois();
let roiX: number | null = null;
let roiY: number | null = null;
let roiW: number | null = null;
let roiH: number | null = null;
let roiNotice = "";
let savingRoi = false;
let barcodeRoi: BarcodeRoi | null = null;
let barcodeSlot = "1";
let barcodeSlots: (BarcodeRoi | null)[] = emptyBarcodeRois();
let barcodeX: number | null = null;
let barcodeY: number | null = null;
let barcodeW: number | null = null;
let barcodeH: number | null = null;
let barcodeNotice = "";
let savingBarcodeRoi = false;
let modelFiles: string[] = [];
let modelName = "";
let modelActive = "best.onnx";
let modelNotice = "";
let savingModel = false;
let updatingModel = false;
let modelsFolder = "";
const DEFAULT_MARKER_URL = "http://marker:8080";
let markerBaseUrl = DEFAULT_MARKER_URL;
let markerKey = "";
let markerSettingsGeneration = 0;
let markerModels: MarkerModelItem[] = [];
let markerModalOpen = false;
let markerLoading = false;
let markerDownloading = "";
let markerDownloadDone = 0;
let markerDownloadTotal: number | null = null;
let markerError = "";
let markerModalError = "";
let stopMarkerProgressListen: (() => void) | null = null;
let updatingReferences = false;
let catalogueOpen = false;
let catalogueEpoch = 0;
let replaceCatalogue = false;
let catalogueWarnings: string[] = [];
let replaceWarningOpen = false;
let replaceCancel: HTMLButtonElement | null = null;
let cropPrompt: { token: number; classes: CropClassPrompt[] } | null = null;
let cropChoices: Record<string, CropLimitAction> = {};
let cropBusy = false;
let cropCancel: HTMLButtonElement | null = null;
let extractIc = "";
let extractDone = 0;
let extractTotal = 0;
let stopExtractListen: (() => void) | null = null;

let toastText = "";
let toastKind: "ok" | "neutral" | "error" = "ok";
let toastTimer: ReturnType<typeof setTimeout> | null = null;
const CONFIDENCE_MIN = 0.15;
const CONFIDENCE_MAX = 0.8;
const CONFIDENCE_DEFAULT = 0.45;
let confidence = CONFIDENCE_DEFAULT;
let confidenceText = "0.45";
let confidenceNotice = "";
let confidenceTimer: ReturnType<typeof setTimeout> | null = null;
let confidenceGeneration = 0;
let confidenceChain: Promise<void> = Promise.resolve();
const MATCH_MIN = 0.5;
const MATCH_MAX = 0.95;
const MATCH_DEFAULT = 0.7;
let matchThreshold = MATCH_DEFAULT;
let matchText = "0.70";
let matchNotice = "";
let matchTimer: ReturnType<typeof setTimeout> | null = null;
let matchGeneration = 0;
let matchChain: Promise<void> = Promise.resolve();
let catalogDebug = false;
let catalogDebugNotice = "";
let catalogDebugGeneration = 0;
let catalogDebugChain: Promise<void> = Promise.resolve();
let dinoTopN = DINO_TOP_DEFAULT;
let dinoTopText = String(DINO_TOP_DEFAULT);
let dinoTopNotice = "";
let dinoTopGeneration = 0;
let dinoTopChain: Promise<void> = Promise.resolve();
const DINO_MODEL_S = "s_reg";
const DINO_MODEL_B = "b_reg";
let dinoModel = DINO_MODEL_S;
let dinoModelSaved = DINO_MODEL_S;
let dinoEmbeddingsStale = false;
let dinoModelNotice = "";
let savingDinoModel = false;
let dinoModelGeneration = 0;
const DETECTOR_OPTIONS = [
	{ value: "auto", label: "Auto" },
	{ value: "yolo", label: "YOLO" },
	{ value: "rf-detr", label: "RF-DETR" },
] as const;
let detector = "auto";
let detectorNotice = "";
let detectorGeneration = 0;
let detectorChain: Promise<void> = Promise.resolve();
let inferenceProviders: string[] = ["cpu"];
let inferenceEp = "cpu";
let inferenceActive = "cpu";
let useOpenVino = false;
let openVinoActive = false;
let inferenceNotice = "";
let inferenceReady = false;
let savingInference = false;
let inferenceGeneration = 0;
let inferenceChain: Promise<void> = Promise.resolve();
let benchmarking = false;
let benchmarkText = "";
type CameraMode = {
	id: string;
	width: number;
	height: number;
	fps: number;
	format?: string;
};

let cameraIndex = 0;
let cameraChoices: number[] = [0];
let cameraModes: CameraMode[] = [];
let cameraModeDefault = "";
let cameraResolution = "";
const DISPLAY_FPS = [15, 20, 25, 30];
const PYLON_PIXEL_FORMATS = [
	"RGB8",
	"BGR8",
	"Mono8",
	"BayerRG8",
	"BayerBG8",
	"BayerGR8",
	"BayerGB8",
];
let cameraType: CameraDriverType = "uvc";
let pylonExposureTimeUs = 15000;
let pylonGainDb = 0;
let pylonPixelFormat = "RGB8";
let savedCameraType: CameraDriverType = "uvc";
let savedPylon: PylonSettings = defaultPylonSettings();
let cameraDisplayFps = 15;
let cameraFocus = 50;
let focusAuto = false;
let cameraBrightness = 50;
let cameraContrast = 50;
let cameraRotate180 = false;
let savedCamera: {
	index: number;
	resolution: string;
	displayFps: number;
	focus: number | null;
	brightness: number;
	contrast: number;
	rotate180: boolean;
} = {
	index: 0,
	resolution: "",
	displayFps: 15,
	focus: 50,
	brightness: 50,
	contrast: 50,
	rotate180: false,
};
let focusText = "50";
let brightnessText = "50";
let contrastText = "50";
let cameraApplyTimer: ReturnType<typeof setTimeout> | null = null;
let cameraPushId = 0;
// Posts stay in order. A slow live update must not land after Reset or Cancel.
let cameraPostChain: Promise<void> = Promise.resolve();
// Last config used to fill the form. A camera change can paint before the file write.
let cameraFile: Record<string, unknown> | null = null;
// Bumped when the form changes. A finished file write paints only if it is still current.
let cameraFileVersion = 0;
let cameraNotice = "";
let cameraListNotice = "";
let previewNotice = "";
let previewChannel: BroadcastChannel | null = null;
let savingCamera = false;
let trainingDir = "";
let trainingNotice = "";
let savingTraining = false;
let configLoadId = 0;
type PartRuleDraft = PartRule & { id: number };
let partRules: PartRuleDraft[] = [];
let partNotice = "";
let savingParts = false;
let partLoadId = 0;
let partRuleSeq = 0;
let partClasses: string[] = [];
let partClassMessage = "Load a model to choose classes.";
let partClassesReady = false;
let partClassLoadId = 0;

const PREVIEW_LABEL = "camera-preview";
const PREVIEW_CHANNEL = "ls-vision-camera-preview";

function isModeId(value: string): boolean {
	return /^\d+x\d+@\d+(\.\d{1,3})?$/.test(value);
}

function modeLabel(mode: CameraMode): string {
	const fps = Number.isInteger(mode.fps)
		? String(mode.fps)
		: mode.fps.toFixed(2).replace(/0+$/, "").replace(/\.$/, "");
	return `${mode.width}×${mode.height} · ${fps} fps`;
}

function storedUnlocked(): boolean {
	if (typeof sessionStorage === "undefined") return false;
	return sessionStorage.getItem(UNLOCK_KEY) === "1";
}

function storedSection(): SettingsSection {
	if (typeof sessionStorage === "undefined") return "camera";
	const value = sessionStorage.getItem(SECTION_KEY);
	if (
		value === "camera" ||
		value === "capture" ||
		value === "training" ||
		value === "parts" ||
		value === "database"
	) {
		return value;
	}
	return "camera";
}

function selectSection(next: SettingsSection) {
	section = next;
	sessionStorage.setItem(SECTION_KEY, next);
	if (next === "camera") void loadCameraSettings();
	if (next === "training") void loadModel();
	if (next === "parts") {
		void loadPartRules();
		void loadPartClasses();
	}
}

function focusOnMount(node: HTMLInputElement) {
	node.focus();
	requestAnimationFrame(() => {
		if (node.isConnected) node.focus();
	});
}

function errorMessage(err: unknown, fallback: string): string {
	return err instanceof Error && err.message ? err.message : fallback;
}

function readSource(value: unknown): BomSource {
	if (value === "mssql" || value === "api" || value === "json") return value;
	return "json";
}

function readApi(value: unknown) {
	apiDescriptionPath = DEFAULT_DESCRIPTION_PATH;
	if (!value || typeof value !== "object") {
		resultsPath = "";
		return;
	}
	const api = value as {
		baseUrl?: unknown;
		path?: unknown;
		key?: unknown;
		descriptionPath?: unknown;
		resultsPath?: unknown;
	};
	if (typeof api.baseUrl === "string") apiBaseUrl = api.baseUrl;
	if (typeof api.path === "string") apiPath = api.path;
	if (typeof api.key === "string") apiKey = api.key;
	if ("descriptionPath" in api) {
		apiDescriptionPath =
			typeof api.descriptionPath === "string" ? api.descriptionPath : "";
	}
	resultsPath = typeof api.resultsPath === "string" ? api.resultsPath : "";
}

function descriptionPathError(value: string): string {
	const path = value.trim();
	if (!path) return "";
	if (path.length > 200 || /\s/.test(path) || path.includes("://")) {
		return "Enter a path such as /VisionAppApi/ListInventoryDescription.";
	}
	return "";
}

function resultsPathError(value: string): string {
	const path = value.trim();
	if (!path) return "";
	if (path.length > 200 || /\s/.test(path) || path.includes("://")) {
		return "Enter a path such as /VisionAppApi/SubmitResult.";
	}
	return "";
}

function apiBaseUrlError(value: string): string {
	const url = value.trim();
	if (!url) return "";
	try {
		const parsed = new URL(url);
		if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
			return "Base URL must start with http:// or https://";
		}
		if (!parsed.host) return "Base URL must start with http:// or https://";
	} catch {
		return "Base URL must start with http:// or https://";
	}
	return "";
}

function asRoi(value: unknown): DetectRoi | null {
	return parseDetectRoi(value);
}

function showRoiSlot() {
	const index = Number(roiSlot);
	if (!Number.isInteger(index) || index < 1 || index > DETECT_SLOT_COUNT) {
		fillRoi(null);
		return;
	}
	fillRoi(roiSlots[index - 1] ?? null);
}

function onRoiSlotChange(event: Event) {
	const target = event.currentTarget;
	if (!(target instanceof HTMLSelectElement)) return;
	roiSlot = target.value;
	roiNotice = "";
	showRoiSlot();
}

function fillRoi(value: DetectRoi | null) {
	roi = value;
	roiX = value ? value.x : null;
	roiY = value ? value.y : null;
	roiW = value ? value.w : null;
	roiH = value ? value.h : null;
}

function round4(value: number): number {
	return Math.round(value * 10000) / 10000;
}

function readRoiFields(): DetectRoi | null {
	if (roiX === null || roiY === null || roiW === null || roiH === null) {
		return null;
	}
	const next = {
		x: round4(roiX),
		y: round4(roiY),
		w: round4(roiW),
		h: round4(roiH),
		enabled: roi?.enabled !== false,
	};
	if (next.x < 0 || next.y < 0 || next.w < 0.01 || next.h < 0.01) return null;
	if (next.w > 1 || next.h > 1) return null;
	if (next.x + next.w > 1.0001 || next.y + next.h > 1.0001) return null;
	return next;
}

function showBarcodeSlot() {
	const index = Number(barcodeSlot);
	if (!Number.isInteger(index) || index < 1 || index > BARCODE_SLOT_COUNT) {
		fillBarcodeRoi(null);
		return;
	}
	fillBarcodeRoi(barcodeSlots[index - 1] ?? null);
}

function selectBarcodeSlot(slot: number) {
	barcodeSlot = String(slot);
	barcodeNotice = "";
	showBarcodeSlot();
}

function onBarcodeSlotChange(event: Event) {
	const target = event.currentTarget;
	if (!(target instanceof HTMLSelectElement)) return;
	barcodeSlot = target.value;
	barcodeNotice = "";
	showBarcodeSlot();
}

function barcodeSlotSquareClass(
	slot: number,
	box: BarcodeRoi | null,
	selected: boolean,
): string {
	const ring = selected ? " ring-2 ring-white" : "";
	if (!box) return `border-neutral-700 bg-neutral-800 text-neutral-500${ring}`;
	if (slot === 1)
		return `border-emerald-400 bg-emerald-500 text-neutral-950${ring}`;
	return `border-cyan-400 bg-cyan-500 text-neutral-950${ring}`;
}

function fillBarcodeRoi(value: BarcodeRoi | null) {
	barcodeRoi = value;
	barcodeX = value ? value.x : null;
	barcodeY = value ? value.y : null;
	barcodeW = value ? value.width : null;
	barcodeH = value ? value.height : null;
}

function readBarcodeFields(): BarcodeRoi | null {
	if (
		barcodeX === null ||
		barcodeY === null ||
		barcodeW === null ||
		barcodeH === null
	) {
		return null;
	}
	const next = {
		x: round4(barcodeX),
		y: round4(barcodeY),
		width: round4(barcodeW),
		height: round4(barcodeH),
	};
	if (next.x < 0 || next.y < 0 || next.width < 0.01 || next.height < 0.01)
		return null;
	if (next.width > 1 || next.height > 1) return null;
	if (next.x + next.width > 1.0001 || next.y + next.height > 1.0001)
		return null;
	return next;
}

type BomDocument = {
	source?: unknown;
	mssql?: {
		auth?: unknown;
		server?: unknown;
		database?: unknown;
		user?: unknown;
		password?: unknown;
		driver?: unknown;
	};
	api?: unknown;
	model?: unknown;
};

function stringField(value: unknown): string {
	return typeof value === "string" ? value : "";
}

function applyBomSource(data: BomDocument) {
	source = readSource(data.source);
	auth = data.mssql?.auth === "sql" ? "sql" : "windows";
	mssql = {
		server: stringField(data.mssql?.server),
		database: stringField(data.mssql?.database),
		user: auth === "windows" ? "" : stringField(data.mssql?.user),
	};
	mssqlPassword = auth === "windows" ? "" : stringField(data.mssql?.password);
	readApi(data.api);
}

async function invokeRust<T>(
	command: string,
	args?: Record<string, unknown>,
): Promise<T> {
	const { invoke } = await import("@tauri-apps/api/core");
	return invoke<T>(command, args);
}

async function loadDocument(): Promise<Record<string, unknown>> {
	return await invokeRust<Record<string, unknown>>("load_local_config");
}

async function storeDocument(
	config: Record<string, unknown>,
): Promise<Record<string, unknown>> {
	return await invokeRust<Record<string, unknown>>("save_local_config", {
		config,
	});
}

function objectField(value: unknown): Record<string, unknown> {
	if (!value || typeof value !== "object" || Array.isArray(value)) return {};
	return value as Record<string, unknown>;
}

function cleanErp(
	nameRaw: string,
	urlRaw: string,
): { name: string; url: string } | string {
	const name = nameRaw.trim().replace(/\s+/g, " ");
	const url = urlRaw.trim();
	if (name.length > 40) return "Button name must be 40 characters or fewer";
	if (url.length > 2000) return "URL is too long";
	if (!url) {
		if (name) return "URL is required";
		return { name: "", url: "" };
	}
	let parsed: URL;
	try {
		parsed = new URL(url);
	} catch {
		return "URL must start with http:// or https://";
	}
	if (
		(parsed.protocol !== "http:" && parsed.protocol !== "https:") ||
		!parsed.hostname
	) {
		return "URL must start with http:// or https://";
	}
	return { name: name || "ERP", url };
}

async function loadSource() {
	const id = ++configLoadId;
	notice = "";
	try {
		const data = await invokeRust<BomDocument>("load_local_config");
		if (id !== configLoadId) return;
		applyBomSource(data);
		await loadErp();
		await loadScan();
		await loadTestMode();
		await loadMetrology();
		await loadRoi();
		await loadModel();
		await loadPartRules();
		if (section === "parts") await loadPartClasses();
	} catch (err: unknown) {
		if (id !== configLoadId) return;
		notice = invokeError(err, "Could not load vision/config.local.json.");
	}
}

function readModelFiles(value: unknown): string[] {
	if (!Array.isArray(value)) return [];
	return value.filter(
		(item): item is string => typeof item === "string" && item.length > 0,
	);
}

function applyModel(data: {
	model?: unknown;
	active?: unknown;
	files?: unknown;
}) {
	modelFiles = readModelFiles(data.files);
	const active = typeof data.active === "string" ? data.active.trim() : "";
	modelActive = active || "best.onnx";
	const selected = typeof data.model === "string" ? data.model : "";
	if (modelFiles.includes(selected)) modelName = selected;
	else if (modelFiles.includes(modelActive)) modelName = modelActive;
	else modelName = modelFiles[0] ?? "";
}

function matchFile(name: string, files: string[]): string {
	const cleaned = name.trim().toLowerCase();
	if (!cleaned) return "";
	return files.find((item) => item.toLowerCase() === cleaned) ?? "";
}

async function loadModelFromRust() {
	const files = await invokeRust<string[]>("list_vision_models");
	const config = await invokeRust<BomDocument>("load_local_config");
	const stored = stringField(config.model);
	const match = matchFile(stored, files);
	const fallback =
		matchFile("best.onnx", files) ||
		matchFile("best.pt", files) ||
		files.find((item) => item.toLowerCase().endsWith(".onnx")) ||
		"";
	applyModel({
		model: match,
		active: match || fallback || "best.onnx",
		files,
	});
	if (stored.trim() && !match) {
		modelNotice = fallback
			? `${stored.trim()} was not found. Using ${fallback}.`
			: `${stored.trim()} was not found. best.onnx was not found.`;
		return;
	}
	modelNotice = "";
}

async function loadModelsFolder() {
	try {
		const folder = await invokeRust<string>("models_folder");
		modelsFolder = folder.trim();
	} catch (err: unknown) {
		modelsFolder = "";
		if (!modelNotice) {
			modelNotice = invokeError(err, "Could not find the models folder");
		}
	}
}

async function openModelsFolder() {
	try {
		await invokeRust("open_models_folder");
	} catch (err: unknown) {
		modelNotice = invokeError(err, "Could not open the models folder");
	}
}

async function loadMarkerSettings() {
	const generation = markerSettingsGeneration;
	try {
		const data = await loadDocument();
		if (generation !== markerSettingsGeneration) return;
		const marker = objectField(data.marker);
		const savedUrl =
			typeof marker.baseUrl === "string" ? marker.baseUrl.trim() : "";
		markerBaseUrl = savedUrl || DEFAULT_MARKER_URL;
		markerKey = typeof marker.key === "string" ? marker.key : "";
	} catch {
		// Leave defaults in place if config could not be read.
	}
}

async function loadModel() {
	try {
		await loadModelFromRust();
	} catch (err: unknown) {
		modelNotice = invokeError(err, "Could not load the model list");
	}
	await loadModelsFolder();
	await loadMarkerSettings();
	await loadConfidence();
	await loadMatchThreshold();
	await loadDinoModel();
}

function clampConfidence(value: number): number {
	if (!Number.isFinite(value)) return CONFIDENCE_DEFAULT;
	const clamped = Math.min(CONFIDENCE_MAX, Math.max(CONFIDENCE_MIN, value));
	return Math.round(clamped * 100) / 100;
}

function showConfidence(value: number) {
	confidence = clampConfidence(value);
	confidenceText = confidence.toFixed(2);
}

function confidenceFill(): number {
	return (
		((confidence - CONFIDENCE_MIN) / (CONFIDENCE_MAX - CONFIDENCE_MIN)) * 100
	);
}

function cancelConfidenceSave() {
	if (confidenceTimer === null) return;
	clearTimeout(confidenceTimer);
	confidenceTimer = null;
}

function queueConfidenceSave() {
	cancelConfidenceSave();
	confidenceTimer = setTimeout(() => {
		confidenceTimer = null;
		const run = confidenceChain.then(persistConfidence, persistConfidence);
		confidenceChain = run.then(
			() => undefined,
			() => undefined,
		);
	}, 200);
}

async function loadConfidence() {
	const generation = confidenceGeneration;
	try {
		const data = await loadDocument();
		if (generation !== confidenceGeneration) return;
		showConfidence(
			typeof data.confidence === "number"
				? data.confidence
				: CONFIDENCE_DEFAULT,
		);
	} catch (err: unknown) {
		if (generation !== confidenceGeneration) return;
		confidenceNotice = invokeError(
			err,
			"Could not load the confidence threshold",
		);
	}
}

async function persistConfidence() {
	const generation = ++confidenceGeneration;
	const next = confidence;
	confidenceNotice = "";
	try {
		const current = await loadDocument();
		if (generation !== confidenceGeneration || next !== confidence) return;
		current.confidence = next;
		await storeDocument(current);
		if (generation !== confidenceGeneration) return;
		confidenceNotice = `Saved. Confidence is ${next.toFixed(2)}.`;
	} catch (err: unknown) {
		if (generation !== confidenceGeneration) return;
		confidenceNotice = invokeError(
			err,
			"Could not save the confidence threshold",
		);
	}
}

function slideConfidence(raw: string) {
	showConfidence(Number(raw));
	queueConfidenceSave();
}

function stepConfidence(delta: number) {
	showConfidence(confidence + delta);
	queueConfidenceSave();
}

function previewConfidence(raw: string) {
	confidenceText = raw;
	cancelConfidenceSave();
}

function commitConfidence() {
	const parsed = Number(confidenceText);
	if (!Number.isFinite(parsed)) {
		confidenceText = confidence.toFixed(2);
		return;
	}
	showConfidence(parsed);
	queueConfidenceSave();
}

function clampMatch(value: number): number {
	if (!Number.isFinite(value)) return MATCH_DEFAULT;
	const clamped = Math.min(MATCH_MAX, Math.max(MATCH_MIN, value));
	return Math.round(clamped * 100) / 100;
}

function showMatch(value: number) {
	matchThreshold = clampMatch(value);
	matchText = matchThreshold.toFixed(2);
}

function matchFill(): number {
	return ((matchThreshold - MATCH_MIN) / (MATCH_MAX - MATCH_MIN)) * 100;
}

function cancelMatchSave() {
	if (matchTimer === null) return;
	clearTimeout(matchTimer);
	matchTimer = null;
}

function queueMatchSave() {
	cancelMatchSave();
	matchTimer = setTimeout(() => {
		matchTimer = null;
		const run = matchChain.then(persistMatch, persistMatch);
		matchChain = run.then(
			() => undefined,
			() => undefined,
		);
	}, 200);
}

function normalizeDetector(value: unknown): string {
	if (value === "yolo" || value === "rf-detr") return value;
	return "auto";
}

function normalizeDinoModel(value: unknown): string {
	return value === DINO_MODEL_B ? DINO_MODEL_B : DINO_MODEL_S;
}

function dinoFileName(model: string): string {
	return model === DINO_MODEL_B
		? "dinov2_vitb14_reg.onnx"
		: "dinov2_vits14_reg.onnx";
}

function dinoSavedText(
	fileName: string,
	stale: boolean,
	sessionMessage: string,
): string {
	let text = `Saved. DINOv2 model is ${fileName}.`;
	if (stale) {
		text +=
			" Catalogue embeddings are marked stale. The next extract uses this model.";
	}
	if (sessionMessage && !sessionMessage.includes("session is ready")) {
		text += ` ${sessionMessage}`;
	}
	return text;
}

async function loadDinoModel() {
	const generation = dinoModelGeneration;
	try {
		const data = await invokeRust<{
			model?: unknown;
			message?: unknown;
			embeddingsStale?: unknown;
			loaded?: unknown;
		}>("dino_model_status");
		if (generation !== dinoModelGeneration || savingDinoModel) return;
		dinoModel = normalizeDinoModel(data.model);
		dinoModelSaved = dinoModel;
		dinoEmbeddingsStale = data.embeddingsStale === true;
		if (
			data.loaded === false &&
			typeof data.message === "string" &&
			data.message
		) {
			dinoModelNotice = data.message;
		}
	} catch (err: unknown) {
		if (generation !== dinoModelGeneration) return;
		dinoModelNotice = invokeError(err, "Could not load the DINOv2 model");
	}
}

function onDinoModelChange() {
	const choice = dinoModel;
	const generation = ++dinoModelGeneration;
	const previous = dinoModelSaved;
	savingDinoModel = true;
	dinoModelNotice = "";
	void invokeRust<{
		model?: unknown;
		message?: unknown;
		embeddingsStale?: unknown;
	}>("set_dino_model", { model: choice })
		.then((data) => {
			if (generation !== dinoModelGeneration) return;
			dinoModel = normalizeDinoModel(data.model);
			dinoModelSaved = dinoModel;
			dinoEmbeddingsStale = data.embeddingsStale === true;
			const sessionMessage =
				typeof data.message === "string" ? data.message : "";
			dinoModelNotice = dinoSavedText(
				dinoFileName(dinoModel),
				dinoEmbeddingsStale,
				sessionMessage,
			);
		})
		.catch((err: unknown) => {
			if (generation !== dinoModelGeneration) return;
			dinoModel = previous;
			dinoModelNotice = invokeError(err, "Could not save the DINOv2 model");
		})
		.finally(() => {
			if (generation === dinoModelGeneration) savingDinoModel = false;
		});
}

function detectorSaved(choice: string): string {
	if (choice === "yolo") return "Saved. Decoder is YOLO.";
	if (choice === "rf-detr") return "Saved. Decoder is RF-DETR.";
	return "Saved. Decoder is Auto.";
}

function onDetectorChange() {
	const choice = detector;
	const generation = ++detectorGeneration;
	detectorChain = detectorChain
		.catch(() => undefined)
		.then(() => persistDetector(choice, generation));
}

async function persistDetector(choice: string, generation: number) {
	detectorNotice = "";
	try {
		const current = await loadDocument();
		if (generation !== detectorGeneration) return;
		current.detector = choice;
		await storeDocument(current);
		if (generation !== detectorGeneration) return;
		detectorNotice = detectorSaved(choice);
	} catch (err: unknown) {
		if (generation !== detectorGeneration) return;
		detectorNotice = invokeError(err, "Could not save the decoder");
	}
}

async function loadMatchThreshold() {
	const generation = matchGeneration;
	const debugGeneration = catalogDebugGeneration;
	const decoderGeneration = detectorGeneration;
	const topGeneration = dinoTopGeneration;
	try {
		const data = await loadDocument();
		if (generation !== matchGeneration) return;
		showMatch(
			typeof data.matchThreshold === "number"
				? data.matchThreshold
				: MATCH_DEFAULT,
		);
		if (debugGeneration === catalogDebugGeneration) {
			catalogDebug = data.catalogDebug === true;
		}
		if (topGeneration === dinoTopGeneration) {
			showDinoTop(clampDinoTopN(data.dinoTopN));
		}
		if (decoderGeneration === detectorGeneration) {
			detector = normalizeDetector(data.detector);
		}
	} catch (err: unknown) {
		if (generation !== matchGeneration) return;
		matchNotice = invokeError(err, "Could not load the match threshold");
	}
}

function showDinoTop(value: number) {
	dinoTopN = value;
	dinoTopText = String(value);
}

function commitDinoTop() {
	const parsed = Number(dinoTopText);
	if (!Number.isInteger(parsed)) {
		dinoTopText = String(dinoTopN);
		return;
	}
	const next = clampDinoTopN(parsed);
	if (next === dinoTopN && dinoTopText === String(next)) return;
	showDinoTop(next);
	const generation = ++dinoTopGeneration;
	dinoTopNotice = "";
	dinoTopChain = dinoTopChain
		.catch(() => undefined)
		.then(() => persistDinoTop(next, generation));
}

async function persistDinoTop(next: number, generation: number) {
	try {
		const current = await loadDocument();
		if (generation !== dinoTopGeneration || next !== dinoTopN) return;
		current.dinoTopN = next;
		await storeDocument(current);
		if (generation !== dinoTopGeneration) return;
		dinoTopNotice = `Saved. DINOv2 matches is ${next}.`;
	} catch (err: unknown) {
		if (generation !== dinoTopGeneration) return;
		dinoTopNotice = invokeError(err, "Could not save the DINOv2 match count");
	}
}

async function persistMatch() {
	const generation = ++matchGeneration;
	const next = matchThreshold;
	matchNotice = "";
	try {
		const current = await loadDocument();
		if (generation !== matchGeneration || next !== matchThreshold) return;
		current.matchThreshold = next;
		await storeDocument(current);
		if (generation !== matchGeneration) return;
		matchNotice = `Saved. Match threshold is ${next.toFixed(2)}.`;
	} catch (err: unknown) {
		if (generation !== matchGeneration) return;
		matchNotice = invokeError(err, "Could not save the match threshold");
	}
}

function slideMatch(raw: string) {
	showMatch(Number(raw));
	queueMatchSave();
}

function stepMatch(delta: number) {
	showMatch(matchThreshold + delta);
	queueMatchSave();
}

function previewMatch(raw: string) {
	matchText = raw;
	cancelMatchSave();
}

function commitMatch() {
	const parsed = Number(matchText);
	if (!Number.isFinite(parsed)) {
		matchText = matchThreshold.toFixed(2);
		return;
	}
	showMatch(parsed);
	queueMatchSave();
}

function onCatalogDebugChange(event: Event) {
	const input = event.currentTarget;
	if (!(input instanceof HTMLInputElement)) return;
	const enabled = input.checked;
	catalogDebug = enabled;
	const generation = ++catalogDebugGeneration;
	catalogDebugChain = catalogDebugChain
		.catch(() => undefined)
		.then(() => persistCatalogDebug(enabled, generation));
}

async function persistCatalogDebug(enabled: boolean, generation: number) {
	catalogDebugNotice = "";
	try {
		const current = await loadDocument();
		if (generation !== catalogDebugGeneration) return;
		current.catalogDebug = enabled;
		await storeDocument(current);
		if (generation !== catalogDebugGeneration) return;
		catalogDebugNotice = enabled
			? "Saved. Catalogue candidates are included."
			: "Saved. Catalogue candidates are hidden.";
	} catch (err: unknown) {
		if (generation !== catalogDebugGeneration) return;
		catalogDebug = !enabled;
		catalogDebugNotice = invokeError(
			err,
			"Could not save the catalogue debug flag",
		);
	}
}

function modelNoticeClass(text: string): string {
	if (
		text.startsWith("Updated ") ||
		text.startsWith("Downloaded ") ||
		text.startsWith("Saved.") ||
		text === "No file selected."
	) {
		return "text-neutral-200";
	}
	return "text-red-300";
}

function inferenceLabel(id: string): string {
	if (id === "directml") return "DirectML";
	if (id === "cuda") return "CUDA";
	if (id === "openvino") return "OpenVINO";
	return "CPU";
}

$: inferenceBackend = openVinoActive
	? "OpenVINO"
	: inferenceLabel(inferenceActive);

function applyInference(data: {
	providers?: unknown;
	selected?: unknown;
	active?: unknown;
	message?: unknown;
	useOpenVino?: unknown;
	openVinoActive?: unknown;
}) {
	const providers = Array.isArray(data.providers)
		? data.providers.filter(
				(item): item is string =>
					item === "cpu" || item === "directml" || item === "cuda",
			)
		: [];
	inferenceProviders = providers.length > 0 ? providers : ["cpu"];
	const selected = typeof data.selected === "string" ? data.selected : "";
	inferenceEp = inferenceProviders.includes(selected)
		? selected
		: inferenceProviders[0];
	const active = typeof data.active === "string" ? data.active : "";
	inferenceActive = inferenceProviders.includes(active) ? active : inferenceEp;
	useOpenVino = data.useOpenVino === true;
	openVinoActive = data.openVinoActive === true;
	inferenceNotice = typeof data.message === "string" ? data.message : "";
	inferenceReady = true;
}

async function loadInference() {
	const generation = inferenceGeneration;
	try {
		const data = await invokeRust<{
			providers?: unknown;
			selected?: unknown;
			active?: unknown;
			message?: unknown;
			useOpenVino?: unknown;
			openVinoActive?: unknown;
		}>("inference_status");
		if (generation !== inferenceGeneration || savingInference) return;
		applyInference(data);
	} catch (err: unknown) {
		if (generation !== inferenceGeneration || savingInference) return;
		inferenceProviders = ["cpu"];
		inferenceEp = "cpu";
		inferenceActive = "cpu";
		useOpenVino = false;
		openVinoActive = false;
		inferenceNotice = invokeError(err, "Could not list inference providers.");
		inferenceReady = true;
	}
}

function onInferenceChange() {
	const choice = inferenceEp;
	const generation = ++inferenceGeneration;
	inferenceChain = inferenceChain
		.catch(() => undefined)
		.then(() => persistInference(choice, generation));
}

async function persistInference(choice: string, generation: number) {
	savingInference = true;
	inferenceNotice = "Starting the session...";
	try {
		const data = await invokeRust<{
			providers?: unknown;
			selected?: unknown;
			active?: unknown;
			message?: unknown;
			useOpenVino?: unknown;
			openVinoActive?: unknown;
		}>("set_inference_ep", { provider: choice });
		if (generation !== inferenceGeneration) return;
		applyInference(data);
	} catch (err: unknown) {
		if (generation !== inferenceGeneration) return;
		const message = invokeError(err, "Could not save the inference provider.");
		try {
			const data = await invokeRust<{
				providers?: unknown;
				selected?: unknown;
				active?: unknown;
				message?: unknown;
				useOpenVino?: unknown;
				openVinoActive?: unknown;
			}>("inference_status");
			if (generation !== inferenceGeneration) return;
			applyInference(data);
		} catch {
			inferenceProviders = inferenceProviders.includes(choice)
				? inferenceProviders
				: ["cpu"];
		}
		inferenceNotice = message;
	} finally {
		if (generation === inferenceGeneration) savingInference = false;
	}
}

function onOpenVinoChange(event: Event) {
	const input = event.currentTarget;
	if (!(input instanceof HTMLInputElement)) return;
	const enabled = input.checked;
	useOpenVino = enabled;
	const generation = ++inferenceGeneration;
	inferenceChain = inferenceChain
		.catch(() => undefined)
		.then(() => persistOpenVino(enabled, generation));
}

async function persistOpenVino(enabled: boolean, generation: number) {
	savingInference = true;
	inferenceNotice = "Starting the session...";
	try {
		const data = await invokeRust<{
			providers?: unknown;
			selected?: unknown;
			active?: unknown;
			message?: unknown;
			useOpenVino?: unknown;
			openVinoActive?: unknown;
		}>("set_use_openvino", { enabled });
		if (generation !== inferenceGeneration) return;
		applyInference(data);
	} catch (err: unknown) {
		if (generation !== inferenceGeneration) return;
		const message = invokeError(err, "Could not save OpenVINO.");
		try {
			const data = await invokeRust<{
				providers?: unknown;
				selected?: unknown;
				active?: unknown;
				message?: unknown;
				useOpenVino?: unknown;
				openVinoActive?: unknown;
			}>("inference_status");
			if (generation !== inferenceGeneration) return;
			applyInference(data);
		} catch {
			useOpenVino = !enabled;
			openVinoActive = false;
		}
		inferenceNotice = message;
	} finally {
		if (generation === inferenceGeneration) savingInference = false;
	}
}

function formatMs(value: number): string {
	if (!Number.isFinite(value)) return "0.0";
	return value.toFixed(1);
}

function formatBenchmark(data: {
	provider?: unknown;
	average_ms?: unknown;
	min_ms?: unknown;
	max_ms?: unknown;
	width?: unknown;
	height?: unknown;
	image?: unknown;
}): string {
	const provider = typeof data.provider === "string" ? data.provider : "cpu";
	const average = typeof data.average_ms === "number" ? data.average_ms : 0;
	const min = typeof data.min_ms === "number" ? data.min_ms : 0;
	const max = typeof data.max_ms === "number" ? data.max_ms : 0;
	const width = typeof data.width === "number" ? data.width : 0;
	const height = typeof data.height === "number" ? data.height : 0;
	const image = typeof data.image === "string" ? data.image : "";
	const resolution = image
		? `${width}×${height} ${image}`
		: `${width}×${height}`;
	return [
		`Active EP: ${inferenceLabel(provider)}`,
		`Average: ${formatMs(average)} ms`,
		`Min / max: ${formatMs(min)} / ${formatMs(max)} ms`,
		`Image: ${resolution}`,
	].join("\n");
}

async function runBenchmark() {
	const generation = inferenceGeneration;
	benchmarking = true;
	benchmarkText = "Running 5 detects...";
	try {
		const data = await invokeRust<{
			provider?: unknown;
			average_ms?: unknown;
			min_ms?: unknown;
			max_ms?: unknown;
			width?: unknown;
			height?: unknown;
			image?: unknown;
		}>("benchmark_detect");
		if (generation !== inferenceGeneration) {
			benchmarkText = "";
			return;
		}
		benchmarkText = formatBenchmark(data);
		await loadInference();
	} catch (err: unknown) {
		if (generation !== inferenceGeneration) {
			benchmarkText = "";
			return;
		}
		benchmarkText = invokeError(err, "Benchmark failed.");
	} finally {
		benchmarking = false;
	}
}

async function saveModel() {
	savingModel = true;
	modelNotice = "";
	try {
		const data = await invokeRust<{
			model?: unknown;
			active?: unknown;
			files?: unknown;
			message?: unknown;
		}>("set_active_model", { filename: modelName });
		applyModel(data);
		void loadPartClasses();
		modelNotice =
			typeof data.message === "string" && data.message ? data.message : "Saved";
	} catch (err: unknown) {
		modelNotice = invokeError(err, "Could not save the model");
	} finally {
		savingModel = false;
	}
}

async function updateModel() {
	updatingModel = true;
	modelNotice = "";
	try {
		const data = await invokeRust<{
			model?: unknown;
			active?: unknown;
			files?: unknown;
			message?: unknown;
		}>("update_model", { filename: modelName });
		const message =
			typeof data.message === "string" && data.message
				? data.message
				: "Updated";
		if (message !== "No file selected.") {
			applyModel(data);
			void loadPartClasses();
		}
		modelNotice = message;
	} catch (err: unknown) {
		modelNotice = invokeError(err, "Could not update the model");
	} finally {
		updatingModel = false;
	}
}

function stopMarkerProgress() {
	const stop = stopMarkerProgressListen;
	stopMarkerProgressListen = null;
	stop?.();
}

function readMarkerProgress(
	payload: unknown,
): { downloaded: number; total: number | null } | null {
	if (!payload || typeof payload !== "object") return null;
	const record = payload as Record<string, unknown>;
	if (
		typeof record.downloaded !== "number" ||
		!Number.isFinite(record.downloaded)
	) {
		return null;
	}
	const total =
		typeof record.total === "number" &&
		Number.isFinite(record.total) &&
		record.total > 0
			? record.total
			: null;
	return { downloaded: record.downloaded, total };
}

async function persistMarkerSettings(baseUrl: string, key: string) {
	try {
		await storeDocument({
			marker: {
				baseUrl,
				key,
			},
		});
	} catch {
		// Best-effort persistence for convenience; listing still proceeds.
	}
}

async function listMarkerModels() {
	if (markerLoading || markerDownloading) return;
	const baseUrl = markerBaseUrl.trim() || DEFAULT_MARKER_URL;
	const key = markerKey.trim();
	markerSettingsGeneration += 1;
	markerBaseUrl = baseUrl;
	markerError = "";
	markerModalError = "";
	markerLoading = true;
	void persistMarkerSettings(baseUrl, key);
	try {
		const list = await invokeRust<MarkerModelItem[]>("list_marker_models", {
			baseUrl,
			key,
		});
		markerModels = Array.isArray(list) ? list : [];
		markerModalOpen = true;
	} catch (err: unknown) {
		const message = invokeError(err, "Could not list models from Marker.");
		if (markerModalOpen) {
			markerModalError = message;
		} else {
			markerError = message;
		}
	} finally {
		markerLoading = false;
	}
}

async function downloadMarkerModel(item: MarkerModelItem) {
	if (markerDownloading || markerLoading) return;
	const baseUrl = markerBaseUrl.trim() || DEFAULT_MARKER_URL;
	const key = markerKey.trim();
	markerDownloading = item.name;
	markerDownloadDone = 0;
	markerDownloadTotal = item.size > 0 ? item.size : null;
	markerModalError = "";
	stopMarkerProgress();
	try {
		const { listen } = await import("@tauri-apps/api/event");
		stopMarkerProgressListen = await listen(
			"marker-download-progress",
			(event) => {
				const progress = readMarkerProgress(event.payload);
				if (!progress) return;
				markerDownloadDone = progress.downloaded;
				if (progress.total !== null) {
					markerDownloadTotal = progress.total;
				}
			},
		);
	} catch {
		stopMarkerProgressListen = null;
	}
	try {
		const data = await invokeRust<{
			model?: unknown;
			active?: unknown;
			files?: unknown;
			message?: unknown;
		}>("download_marker_model", {
			baseUrl,
			key,
			name: item.name,
			downloadUrl: item.downloadUrl,
		});
		applyModel(data);
		void loadPartClasses();
		modelNotice =
			typeof data.message === "string" && data.message
				? data.message
				: `Downloaded ${item.name}.`;
		markerModalOpen = false;
		markerError = "";
	} catch (err: unknown) {
		markerModalError = invokeError(err, `Could not download ${item.name}.`);
	} finally {
		stopMarkerProgress();
		markerDownloading = "";
		markerDownloadDone = 0;
		markerDownloadTotal = null;
	}
}

function closeMarkerModal() {
	if (markerDownloading) return;
	markerModalOpen = false;
	markerModalError = "";
}

function showToast(message: string, kind: "ok" | "neutral" | "error") {
	toastText = message;
	toastKind = kind;
	if (toastTimer) clearTimeout(toastTimer);
	const wait =
		kind === "error"
			? 7000
			: message.includes("Truncated ") || message.includes("Kept all crops")
				? 9000
				: 4500;
	toastTimer = setTimeout(() => {
		toastText = "";
		toastTimer = null;
	}, wait);
}

function toastClass(kind: "ok" | "neutral" | "error"): string {
	if (kind === "error") {
		return "border-red-800 bg-neutral-900 text-red-300";
	}
	return "border-neutral-600 bg-neutral-800 text-neutral-100";
}

async function updateReferences() {
	if (updatingReferences || replaceWarningOpen || cropPrompt) return;
	if (replaceCatalogue) {
		replaceWarningOpen = true;
		await tick();
		replaceCancel?.focus();
		return;
	}
	await runCatalogueImport(false);
}

function cancelReplaceCatalogue() {
	replaceWarningOpen = false;
}

async function confirmReplaceCatalogue() {
	if (updatingReferences) return;
	replaceWarningOpen = false;
	await runCatalogueImport(true);
}

function readCropClass(value: unknown): CropClassPrompt | null {
	if (!value || typeof value !== "object") return null;
	const record = value as Record<string, unknown>;
	const ic = typeof record.ic === "string" ? record.ic.trim() : "";
	const count = record.count;
	const limit = record.limit;
	const dropped = record.dropped;
	if (!ic) return null;
	if (
		typeof count !== "number" ||
		typeof limit !== "number" ||
		typeof dropped !== "number" ||
		!Number.isInteger(count) ||
		!Number.isInteger(limit) ||
		!Number.isInteger(dropped) ||
		count < 0 ||
		limit < 0 ||
		dropped < 0
	) {
		return null;
	}
	const thumbs = Array.isArray(record.thumbs)
		? record.thumbs.filter(
				(item): item is string =>
					typeof item === "string" && item.startsWith("data:image/"),
			)
		: [];
	return {
		ic,
		count,
		limit,
		dropped,
		recent: record.recent === true,
		thumbs,
	};
}

function readCropPrompt(
	data: Record<string, unknown>,
): { token: number; classes: CropClassPrompt[] } | null {
	const token = data.token;
	if (typeof token !== "number" || !Number.isInteger(token) || token <= 0)
		return null;
	if (!Array.isArray(data.classes) || data.classes.length === 0) return null;
	const classes: CropClassPrompt[] = [];
	for (const item of data.classes) {
		const row = readCropClass(item);
		if (!row) return null;
		classes.push(row);
	}
	return { token, classes };
}

function readExtractEvent(
	payload: unknown,
): { ic: string; done: number; total: number } | null {
	if (!payload || typeof payload !== "object") return null;
	const record = payload as Record<string, unknown>;
	const done = record.done;
	const total = record.total;
	const ic = typeof record.ic === "string" ? record.ic : "";
	if (typeof done !== "number" || typeof total !== "number") return null;
	if (!Number.isFinite(done) || !Number.isFinite(total) || total <= 0)
		return null;
	return { ic, done, total };
}

// The fill has to read the counters here. A helper called from the style
// attribute does not subscribe, so the bar stays at 0% while the label moves.
$: extractRatio =
	extractTotal > 0
		? Math.max(0, Math.min(100, Math.round((extractDone / extractTotal) * 100)))
		: 0;

function stopExtractEvents() {
	const stop = stopExtractListen;
	stopExtractListen = null;
	stop?.();
}

async function withExtractProgress(work: () => Promise<void>): Promise<void> {
	extractIc = "";
	extractDone = 0;
	extractTotal = 0;
	stopExtractEvents();
	try {
		const { listen } = await import("@tauri-apps/api/event");
		stopExtractListen = await listen("catalogue-extract", (event) => {
			const row = readExtractEvent(event.payload);
			if (!row) return;
			// The replace path embeds every crop before it returns. Flush each
			// event so the bar moves while that command is still running.
			flushSync(() => {
				extractIc = row.ic;
				extractDone = row.done;
				extractTotal = row.total;
			});
		});
	} catch {
		stopExtractListen = null;
	}
	try {
		await work();
	} finally {
		stopExtractEvents();
	}
}

function readCatalogueWarnings(data: Record<string, unknown>): string[] {
	if (!Array.isArray(data.warnings)) return [];
	return data.warnings.filter(
		(entry): entry is string =>
			typeof entry === "string" && entry.trim().length > 0,
	);
}

function noteCatalogueWarnings(data: Record<string, unknown>) {
	const warnings = readCatalogueWarnings(data);
	if (warnings.length === 0) return;
	catalogueWarnings = warnings;
	for (const warning of warnings) {
		console.warn("Catalogue metrology warning:", warning);
	}
}

function applyCatalogueResult(data: Record<string, unknown>) {
	noteCatalogueWarnings(data);
	const message =
		typeof data.message === "string" && data.message
			? data.message
			: "Could not update the catalogue";
	if (
		message.startsWith("Catalogue loaded ") ||
		message.startsWith("Catalogue updated.")
	) {
		showToast(message, "ok");
		if (catalogueOpen) catalogueEpoch += 1;
	} else if (message === "No file selected.") {
		showToast(message, "neutral");
	} else {
		showToast(message, "error");
	}
}

async function runCatalogueImport(replace: boolean) {
	updatingReferences = true;
	catalogueWarnings = [];
	const outcome: {
		data: Record<string, unknown> | null;
		failed: string;
	} = { data: null, failed: "" };
	try {
		await withExtractProgress(async () => {
			try {
				const result = await invokeRust<Record<string, unknown>>(
					"import_catalogue",
					{ replace },
				);
				if (!result || typeof result !== "object" || Array.isArray(result)) {
					outcome.failed = "Could not update the catalogue";
					return;
				}
				outcome.data = result;
			} catch (err: unknown) {
				outcome.failed = invokeError(err, "Could not update the catalogue");
			}
		});
		if (outcome.failed) {
			showToast(outcome.failed, "error");
			return;
		}
		const data = outcome.data;
		if (!data) {
			showToast("Could not update the catalogue", "error");
			return;
		}
		const message = typeof data.message === "string" ? data.message : "";
		const prompt = readCropPrompt(data);
		if (prompt) {
			noteCatalogueWarnings(data);
			if (message.startsWith("Catalogue loaded ")) {
				showToast(message, "ok");
				cropChoices = {};
				cropPrompt = prompt;
				if (catalogueOpen) catalogueEpoch += 1;
				await tick();
				cropCancel?.focus();
				return;
			}
			showToast(message || "Could not update the catalogue", "error");
			return;
		}
		applyCatalogueResult(data);
	} finally {
		updatingReferences = false;
		extractIc = "";
		extractDone = 0;
		extractTotal = 0;
		if (!cropPrompt) replaceCatalogue = false;
	}
}

function chooseCrop(ic: string, action: CropLimitAction) {
	cropChoices = { ...cropChoices, [ic]: action };
}

function chooseAllCrops(action: CropLimitAction) {
	if (!cropPrompt) return;
	const next: Record<string, CropLimitAction> = {};
	for (const row of cropPrompt.classes) next[row.ic] = action;
	cropChoices = next;
}

function cropChoicesReady(): boolean {
	if (!cropPrompt) return false;
	return cropPrompt.classes.every(
		(row) =>
			cropChoices[row.ic] === "truncate" || cropChoices[row.ic] === "override",
	);
}

// A call alone is not a dependency. Name the objects the function reads.
$: choicesReady = [cropChoices, cropPrompt].length > 0 && cropChoicesReady();

async function confirmCropLimits() {
	if (!cropPrompt || cropBusy || !cropChoicesReady()) return;
	cropBusy = true;
	const token = cropPrompt.token;
	const choices = cropPrompt.classes.map((row) => ({
		ic: row.ic,
		action: cropChoices[row.ic],
	}));
	try {
		const data = await invokeRust<Record<string, unknown>>(
			"finish_catalogue_replace",
			{
				token,
				choices,
			},
		);
		if (!data || typeof data !== "object" || Array.isArray(data)) {
			showToast("Could not update the catalogue", "error");
			return;
		}
		cropPrompt = null;
		cropChoices = {};
		applyCatalogueResult(data);
	} catch (err: unknown) {
		showToast(invokeError(err, "Could not update the catalogue"), "error");
	} finally {
		cropBusy = false;
		if (!cropPrompt) replaceCatalogue = false;
	}
}

async function cancelCropLimits() {
	if (cropBusy || !cropPrompt) return;
	const token = cropPrompt.token;
	cropPrompt = null;
	cropChoices = {};
	replaceCatalogue = false;
	try {
		await invokeRust("cancel_catalogue_replace", { token });
	} catch (err: unknown) {
		showToast(invokeError(err, "Could not cancel the import"), "error");
	}
}

function openReferences() {
	catalogueOpen = true;
}

function closeReferences() {
	catalogueOpen = false;
}

function onReferencesKey(event: KeyboardEvent) {
	if (event.key !== "Escape") return;
	if (markerModalOpen) {
		event.preventDefault();
		event.stopImmediatePropagation();
		if (!markerDownloading) closeMarkerModal();
		return;
	}
	if (cropPrompt) {
		event.preventDefault();
		event.stopImmediatePropagation();
		void cancelCropLimits();
		return;
	}
	if (replaceWarningOpen) {
		event.preventDefault();
		event.stopImmediatePropagation();
		cancelReplaceCatalogue();
		return;
	}
}

async function loadScan() {
	try {
		const data = await loadDocument();
		const seconds = Number(data.scanSeconds);
		if (Number.isInteger(seconds)) scanSeconds = seconds;
		barcodeScanDisabled = data.barcodeScanDisabled === true;
		mixedKits = data.mixedKits === true;
		motionDelayMs = readMotionDelayMs(data.motionDelayMs);
	} catch (err: unknown) {
		scanNotice = invokeError(err, "Could not load the scan interval");
	}
}

async function loadTestMode() {
	try {
		const data = await loadDocument();
		testMode = data.testMode === true;
		skipResultSave = data.skipResultSave !== false;
	} catch (err: unknown) {
		testNotice = invokeError(err, "Could not load Test mode");
	}
}

function applyMetrology(value: unknown) {
	const saved = readMetrology(value);
	metrologyOn = saved.enabled;
	metrologyMargin = saved.marginPercent;
	metrologyMode = saved.thresholdMode;
	metrologyFixed = saved.fixedThreshold;
	metrologyMinArea = saved.minContourAreaPx;
	metrologyLengthTol = saved.lengthToleranceMm;
	metrologyDiameterTol = saved.diameterToleranceMm;
	metrologyUseSam = saved.useSam;
	metrologySamThreshold = saved.samMaskThreshold;
	metrologySamEpsilon = saved.samContourEpsilon;
}

async function loadSamStatus() {
	try {
		const status = await invokeRust<{ loaded?: unknown }>("sam_status");
		samAvailable = status?.loaded === true;
	} catch {
		samAvailable = false;
	}
}

async function loadMetrology() {
	try {
		const data = await loadDocument();
		applyMetrology(data.metrology);
	} catch (err: unknown) {
		metrologyNotice = invokeError(err, "Could not load metrology");
	}
}

async function saveMetrology() {
	savingMetrology = true;
	metrologyNotice = "";
	const previous = {
		enabled: metrologyOn,
		marginPercent: metrologyMargin,
		thresholdMode: metrologyMode,
		fixedThreshold: metrologyFixed,
		minContourAreaPx: metrologyMinArea,
		lengthToleranceMm: metrologyLengthTol,
		diameterToleranceMm: metrologyDiameterTol,
		useSam: metrologyUseSam,
		samMaskThreshold: metrologySamThreshold,
		samContourEpsilon: metrologySamEpsilon,
	};
	try {
		const current = await loadDocument();
		current.metrology = metrologyDocument(previous);
		const saved = await storeDocument(current);
		applyMetrology(saved.metrology);
		postPreviewMetrology(metrologyUseSam);
		metrologyNotice = "Saved";
	} catch (err: unknown) {
		applyMetrology(previous);
		metrologyNotice = errorMessage(err, "Could not save metrology");
	} finally {
		savingMetrology = false;
	}
}

async function loadRoi() {
	try {
		const data = await loadDocument();
		roiSlots = parseDetectRois(data.detectRois, data.detectRoi);
		showRoiSlot();
		barcodeSlots = parseBarcodeRois(data.barcodeRois, data.barcodeRoi);
		showBarcodeSlot();
	} catch (err: unknown) {
		roiNotice = invokeError(err, "Could not load the ROI");
	}
}

async function saveTestMode() {
	savingTest = true;
	testNotice = "";
	const enabled = testMode;
	const skipSave = skipResultSave;
	try {
		const current = await loadDocument();
		current.testMode = enabled;
		current.skipResultSave = skipSave;
		const saved = await storeDocument(current);
		testMode = saved.testMode === true;
		skipResultSave = saved.skipResultSave !== false;
		testNotice = "Saved";
	} catch (err: unknown) {
		testMode = !enabled;
		skipResultSave = !skipSave;
		testNotice = errorMessage(err, "Could not save Test mode");
	} finally {
		savingTest = false;
	}
}

async function loadErp() {
	try {
		const data = await loadDocument();
		const erp = objectField(data.erp);
		erpName = typeof erp.name === "string" ? erp.name : "";
		erpUrl = typeof erp.url === "string" ? erp.url : "";
	} catch (err: unknown) {
		erpNotice = invokeError(err, "Could not load the ERP button");
	}
}

function unlock() {
	if (password !== DEV_PASSWORD) {
		gateMessage = "Wrong password";
		return;
	}
	password = "";
	gateMessage = "";
	unlocked = true;
	sessionStorage.setItem(UNLOCK_KEY, "1");
	postPreviewAdmin();
	loadSource();
	void loadInference();
	if (section === "camera") void loadCameraSettings();
}

function onAuthChange() {
	if (auth === "windows") {
		mssql.user = "";
		mssqlPassword = "";
	}
}

function lock() {
	unlocked = false;
	password = "";
	gateMessage = "";
	mssqlPassword = "";
	sessionStorage.removeItem(UNLOCK_KEY);
	postPreviewAdmin();
}

async function saveScan() {
	savingScan = true;
	scanNotice = "";
	const seconds = Number(scanSeconds);
	if (!Number.isInteger(seconds) || seconds < 1 || seconds > 60) {
		scanNotice = "Enter a whole number of seconds from 1 to 60.";
		savingScan = false;
		return;
	}
	const delay = Number(motionDelayMs);
	if (!Number.isInteger(delay) || delay < 0 || delay > 2000) {
		scanNotice = "Enter a whole number of milliseconds from 0 to 2000.";
		savingScan = false;
		return;
	}
	const disabled = barcodeScanDisabled;
	const mixed = mixedKits;
	try {
		const current = await loadDocument();
		current.scanSeconds = seconds;
		current.barcodeScanDisabled = disabled;
		current.mixedKits = mixed;
		current.motionDelayMs = delay;
		const saved = await storeDocument(current);
		const stored = Number(saved.scanSeconds);
		if (Number.isInteger(stored)) scanSeconds = stored;
		barcodeScanDisabled = saved.barcodeScanDisabled === true;
		mixedKits = saved.mixedKits === true;
		motionDelayMs = readMotionDelayMs(saved.motionDelayMs);
		scanNotice = "Saved";
	} catch (err: unknown) {
		scanNotice = invokeError(err, "Could not save the scan interval");
	} finally {
		savingScan = false;
	}
}

async function saveErp() {
	savingErp = true;
	erpNotice = "";
	const cleaned = cleanErp(erpName, erpUrl);
	if (typeof cleaned === "string") {
		erpNotice = cleaned;
		savingErp = false;
		return;
	}
	try {
		const current = await loadDocument();
		current.erp = cleaned;
		await storeDocument(current);
		erpName = cleaned.name;
		erpUrl = cleaned.url;
		erpNotice = "Saved";
	} catch (err: unknown) {
		erpNotice = invokeError(err, "Could not save the ERP button");
	} finally {
		savingErp = false;
	}
}

let roiWrite: Promise<void> = Promise.resolve();

function enqueueRoi(task: () => Promise<void>): Promise<void> {
	const job = roiWrite.then(task, task);
	roiWrite = job.then(
		() => undefined,
		() => undefined,
	);
	return job;
}

async function postRoi(next: DetectRoi | null) {
	const index = Number(roiSlot);
	if (!Number.isInteger(index) || index < 1 || index > DETECT_SLOT_COUNT) {
		roiNotice = "Choose a slot.";
		return;
	}
	savingRoi = true;
	roiNotice = "";
	try {
		await enqueueRoi(async () => {
			const current = await loadDocument();
			const slots = parseDetectRois(current.detectRois, current.detectRoi);
			const stored = slots.map((item, itemIndex) =>
				itemIndex === index - 1
					? next === null
						? null
						: { ...next, enabled: item?.enabled ?? true }
					: item,
			);
			current.detectRois = stored;
			current.detectRoi = stored[0];
			await storeDocument(current);
			roiSlots = stored;
			if (next === null) showRoiSlot();
			else fillRoi(asRoi(stored[index - 1]));
			roiNotice = "Saved";
		});
	} catch (err: unknown) {
		roiNotice = invokeError(err, "Could not save the ROI");
	} finally {
		savingRoi = false;
	}
}

function toggleSavedSlot(slot: number) {
	const current = roiSlots[slot - 1];
	if (!current) return;
	const enabled = !current.enabled;
	roiSlots = withSlotEnabled(roiSlots, slot, enabled);
	if (roi && Number(roiSlot) === slot) roi = { ...roi, enabled };
	void enqueueRoi(async () => {
		const document = await loadDocument();
		const slots = withSlotEnabled(
			parseDetectRois(document.detectRois, document.detectRoi),
			slot,
			enabled,
		);
		document.detectRois = slots;
		document.detectRoi = slots[0];
		await storeDocument(document);
		roiSlots = slots;
		if (Number(roiSlot) === slot) {
			const saved = slots[slot - 1];
			if (saved && roi) roi = { ...roi, enabled: saved.enabled };
		}
		roiNotice = "Saved";
	}).catch((err: unknown) => {
		roiNotice = invokeError(err, "Could not save the ROI");
		void loadRoi();
	});
}

function slotSquareClass(box: DetectRoi | null): string {
	if (!box) return "border-neutral-700 bg-neutral-800 text-neutral-500";
	if (box.enabled) return "border-green-400 bg-green-500 text-neutral-950";
	return "border-red-500 bg-red-600 text-white";
}

function roiFieldsEmpty(): boolean {
	return roiX === null && roiY === null && roiW === null && roiH === null;
}

function saveRoi() {
	if (!roiSlot) {
		roiNotice = "Choose a slot.";
		return;
	}
	if (roiFieldsEmpty()) {
		void postRoi(null);
		return;
	}
	const next = readRoiFields();
	if (!next) {
		roiNotice =
			"Enter left, top, width, and height as fractions from 0 to 1. The region must be at least 0.01 by 0.01 and stay inside the image.";
		return;
	}
	void postRoi(next);
}

function clearRoi() {
	if (
		roi === null &&
		roiX === null &&
		roiY === null &&
		roiW === null &&
		roiH === null
	) {
		return;
	}
	if (roi === null) {
		fillRoi(null);
		roiNotice = "";
		return;
	}
	void postRoi(null);
}

async function postBarcodeRoi(next: BarcodeRoi | null) {
	const index = Number(barcodeSlot);
	if (!Number.isInteger(index) || index < 1 || index > BARCODE_SLOT_COUNT) {
		barcodeNotice = "Choose a slot.";
		return;
	}
	savingBarcodeRoi = true;
	barcodeNotice = "";
	try {
		await enqueueRoi(async () => {
			const current = await loadDocument();
			const detectSlots = parseDetectRois(
				current.detectRois,
				current.detectRoi,
			);
			const slots = parseBarcodeRois(current.barcodeRois, current.barcodeRoi);
			if (next) {
				const warning = validateBarcodeRoiForSlot(index, next, detectSlots);
				if (warning) {
					barcodeNotice = warning;
					return;
				}
			}
			const stored = slots.map((item, itemIndex) =>
				itemIndex === index - 1 ? next : item,
			);
			current.barcodeRois = stored;
			current.barcodeRoi = stored[0];
			await storeDocument(current);
			barcodeSlots = stored;
			showBarcodeSlot();
			barcodeNotice = "Saved";
		});
	} catch (err: unknown) {
		barcodeNotice = invokeError(err, "Could not save the barcode ROI");
	} finally {
		savingBarcodeRoi = false;
	}
}

function barcodeFieldsEmpty(): boolean {
	return (
		barcodeX === null &&
		barcodeY === null &&
		barcodeW === null &&
		barcodeH === null
	);
}

function saveBarcodeRoi() {
	if (!barcodeSlot) {
		barcodeNotice = "Choose a slot.";
		return;
	}
	if (barcodeFieldsEmpty()) {
		void postBarcodeRoi(null);
		return;
	}
	const next = readBarcodeFields();
	if (!next) {
		barcodeNotice =
			"Enter left, top, width, and height as fractions from 0 to 1. The region must be at least 0.01 by 0.01 and stay inside the image.";
		return;
	}
	void postBarcodeRoi(next);
}

function clearBarcodeRoi() {
	if (
		barcodeRoi === null &&
		barcodeX === null &&
		barcodeY === null &&
		barcodeW === null &&
		barcodeH === null
	) {
		return;
	}
	if (barcodeRoi === null) {
		fillBarcodeRoi(null);
		barcodeNotice = "";
		return;
	}
	void postBarcodeRoi(null);
}

async function saveSource() {
	if (auth === "windows") {
		mssql.user = "";
		mssqlPassword = "";
	} else if (!mssql.user.trim() || !mssqlPassword.trim()) {
		notice =
			"Username and password are required for SQL Server Authentication.";
		return;
	}
	const resultsProblem = resultsPathError(resultsPath);
	if (resultsProblem) {
		notice = resultsProblem;
		return;
	}
	if (source === "api") {
		const problem = apiBaseUrlError(apiBaseUrl);
		if (problem) {
			notice = problem;
			return;
		}
	}
	const endpointProblem = descriptionPathError(apiDescriptionPath);
	if (endpointProblem) {
		notice = endpointProblem;
		return;
	}
	saving = true;
	notice = "";
	try {
		const current =
			await invokeRust<Record<string, unknown>>("load_local_config");
		const mssqlCurrent =
			current.mssql &&
			typeof current.mssql === "object" &&
			!Array.isArray(current.mssql)
				? (current.mssql as Record<string, unknown>)
				: {};
		const driver = stringField(mssqlCurrent.driver).trim();
		const apiCurrent =
			current.api &&
			typeof current.api === "object" &&
			!Array.isArray(current.api)
				? (current.api as Record<string, unknown>)
				: {};
		const saved = await invokeRust<BomDocument>("save_local_config", {
			config: {
				...current,
				source,
				mssql: {
					...mssqlCurrent,
					driver: driver || DEFAULT_SQL_DRIVER,
					server: mssql.server.trim(),
					database: mssql.database.trim(),
					auth,
					user: auth === "windows" ? "" : mssql.user.trim(),
					password: auth === "windows" ? "" : mssqlPassword,
				},
				api: {
					...apiCurrent,
					baseUrl: apiBaseUrl.trim(),
					path: apiPath.trim(),
					key: apiKey.trim(),
					descriptionPath: apiDescriptionPath.trim(),
					resultsPath: resultsPath.trim(),
				},
			},
		});
		applyBomSource(saved);
		if (source === "mssql") {
			notice = "Saved. Inspect queries MSSQL using vision/bom_queries.sql.";
		} else if (source === "api") {
			notice = "Saved. Look up posts the job card number to the API.";
		} else {
			notice = "Saved. Inspect uses vision/sample-bom.json.";
		}
	} catch (err: unknown) {
		notice = invokeError(err, "Could not save vision/config.local.json.");
	} finally {
		saving = false;
	}
}

function blankPartRule(): PartRuleDraft {
	partRuleSeq += 1;
	return {
		id: partRuleSeq,
		parent: "",
		child: "",
		condition: "contains",
		result: "",
	};
}

function showPartRules(value: unknown) {
	partRules = parsePartRules(value).map((rule) => {
		partRuleSeq += 1;
		return { id: partRuleSeq, ...rule };
	});
}

function partRuleProblem(drafts: readonly PartRuleDraft[]): string {
	const filled = drafts.filter(
		(rule) => rule.parent.trim() || rule.child.trim() || rule.result.trim(),
	);
	if (filled.length > PART_RULE_LIMIT) {
		return `Save at most ${PART_RULE_LIMIT} rules.`;
	}
	for (const [index, rule] of drafts.entries()) {
		const parent = rule.parent.trim();
		const child = rule.child.trim();
		const result = rule.result.trim();
		if (!parent && !child && !result) continue;
		const noChild = rule.condition === "no-child";
		if (!parent || !result || (!noChild && !child)) {
			return noChild
				? `Rule ${index + 1} needs a parent class and a result IC.`
				: `Rule ${index + 1} needs a parent class, a child class, and a result IC.`;
		}
		if (
			parent.length > PART_LABEL_LIMIT ||
			child.length > PART_LABEL_LIMIT ||
			result.length > PART_LABEL_LIMIT
		) {
			return `Rule ${index + 1} must be ${PART_LABEL_LIMIT} characters or fewer.`;
		}
	}
	return "";
}

function partRulesFromDrafts(drafts: readonly PartRuleDraft[]): PartRule[] {
	const rules: PartRule[] = [];
	for (const rule of drafts) {
		const parent = rule.parent.trim();
		const child = rule.child.trim();
		const result = rule.result.trim();
		if (!parent && !child && !result) continue;
		const condition: PartCondition =
			rule.condition === "no-child" ? "no-child" : "contains";
		if (!parent || !result || (condition === "contains" && !child)) continue;
		rules.push({ parent, child, condition, result });
	}
	return rules;
}

async function loadPartClasses() {
	const id = ++partClassLoadId;
	try {
		const data = await invokeRust<{
			model?: unknown;
			classes?: unknown;
			message?: unknown;
		}>("model_class_names");
		if (id !== partClassLoadId) return;
		partClasses = Array.isArray(data.classes)
			? data.classes.filter(
					(item): item is string => typeof item === "string" && item.length > 0,
				)
			: [];
		const message = typeof data.message === "string" ? data.message.trim() : "";
		partClassMessage = partClasses.length
			? ""
			: message || "Load a model to choose classes.";
		partClassesReady = true;
	} catch {
		if (id !== partClassLoadId) return;
		partClasses = [];
		partClassMessage = "Load a model to choose classes.";
		partClassesReady = true;
	}
}

async function loadPartRules() {
	const epoch = ++partLoadId;
	try {
		const data = await loadDocument();
		if (epoch !== partLoadId || savingParts) return;
		showPartRules(data.partRules);
	} catch (err: unknown) {
		if (epoch !== partLoadId) return;
		partNotice = invokeError(err, "Could not load part rules");
	}
}

function addPartRule() {
	if (partRules.length >= PART_RULE_LIMIT) {
		partNotice = `Save at most ${PART_RULE_LIMIT} rules.`;
		return;
	}
	partNotice = "";
	partRules = [...partRules, blankPartRule()];
}

function removePartRule(id: number) {
	partNotice = "";
	partRules = partRules.filter((rule) => rule.id !== id);
}

function movePartRule(id: number, delta: number) {
	const index = partRules.findIndex((rule) => rule.id === id);
	const target = index + delta;
	if (index < 0 || target < 0 || target >= partRules.length) return;
	const next = partRules.slice();
	const [row] = next.splice(index, 1);
	next.splice(target, 0, row);
	partRules = next;
}

async function savePartRules() {
	const problem = partRuleProblem(partRules);
	if (problem) {
		partNotice = problem;
		return;
	}
	const rules = partRulesFromDrafts(partRules);
	savingParts = true;
	partLoadId += 1;
	partNotice = "";
	try {
		const current = await loadDocument();
		current.partRules = rules;
		const saved = await storeDocument(current);
		showPartRules(saved.partRules);
		partNotice = rules.length
			? `Saved. ${rules.length} part ${rules.length === 1 ? "rule" : "rules"}.`
			: "Saved. No part rules, so classes stay as the model named them.";
	} catch (err: unknown) {
		partNotice = invokeError(err, "Could not save part rules");
	} finally {
		partLoadId += 1;
		savingParts = false;
	}
}

function cameraList(value: unknown): number[] {
	if (!Array.isArray(value)) return [];
	const found: number[] = [];
	for (const item of value) {
		if (typeof item !== "number" || !Number.isInteger(item) || item < 0)
			continue;
		if (!found.includes(item)) found.push(item);
	}
	found.sort((left, right) => left - right);
	return found;
}

function levelValue(value: unknown): number | null {
	if (typeof value !== "number" || !Number.isInteger(value)) return null;
	if (value < 0 || value > 100) return null;
	return value;
}

function clampLevel(value: number): number {
	const next = Math.round(Number(value));
	if (!Number.isInteger(next)) return 50;
	return Math.min(100, Math.max(0, next));
}

function nudgeLevel(value: number, delta: number): number {
	return clampLevel(value + delta);
}

function rememberLevels() {
	focusText = String(cameraFocus);
	brightnessText = String(cameraBrightness);
	contrastText = String(cameraContrast);
}

function wholeLevel(raw: string): number | null {
	const text = raw.trim();
	if (!/^\d{1,3}$/.test(text)) return null;
	return Number(text);
}

function cancelCameraApply() {
	if (cameraApplyTimer !== null) {
		clearTimeout(cameraApplyTimer);
		cameraApplyTimer = null;
	}
	cameraPushId += 1;
}

function scheduleCameraApply() {
	cameraPushId += 1;
	const id = cameraPushId;
	if (cameraApplyTimer !== null) clearTimeout(cameraApplyTimer);
	cameraApplyTimer = setTimeout(() => {
		cameraApplyTimer = null;
		void pushCameraSettings(id);
	}, 200);
}

function previewDraft(
	raw: string,
	setText: (value: string) => void,
	assign: (value: number) => void,
) {
	setText(raw);
	const parsed = wholeLevel(raw);
	if (parsed === null || parsed > 100) {
		cancelCameraApply();
		return;
	}
	assign(parsed);
	scheduleCameraApply();
}

function commitDraft(
	raw: string,
	current: number,
	assign: (value: number) => void,
	setText: (value: string) => void,
) {
	const parsed = wholeLevel(raw);
	if (parsed === null) {
		setText(String(current));
		return;
	}
	const next = clampLevel(parsed);
	assign(next);
	setText(String(next));
	if (next !== current) scheduleCameraApply();
}

function stepLevel(
	current: number,
	delta: number,
	assign: (value: number) => void,
	setText: (value: string) => void,
) {
	const next = nudgeLevel(current, delta);
	assign(next);
	setText(String(next));
	if (next !== current) scheduleCameraApply();
}

function slideLevel(
	raw: string,
	current: number,
	assign: (value: number) => void,
	setText: (value: string) => void,
) {
	const next = clampLevel(Number(raw));
	assign(next);
	setText(String(next));
	if (next !== current) scheduleCameraApply();
}

function cameraSettingsBody() {
	cameraFocus = clampLevel(cameraFocus);
	cameraBrightness = clampLevel(cameraBrightness);
	cameraContrast = clampLevel(cameraContrast);
	return {
		index: Number(cameraIndex),
		resolution: cameraResolution,
		displayFps: readDisplayFps(cameraDisplayFps),
		focus: focusAuto ? null : cameraFocus,
		brightness: cameraBrightness,
		contrast: cameraContrast,
		rotate180: cameraRotate180,
	};
}

function currentPylonSettings(): PylonSettings {
	const defaults = defaultPylonSettings();
	const exposure = Number(pylonExposureTimeUs);
	const gain = Number(pylonGainDb);
	const format = pylonPixelFormat.trim();
	return {
		exposureTimeUs:
			Number.isFinite(exposure) && exposure >= 1 && exposure <= 1_000_000
				? exposure
				: defaults.exposureTimeUs,
		gainDb:
			Number.isFinite(gain) && gain >= 0 && gain <= 48 ? gain : defaults.gainDb,
		pixelFormat:
			format.length > 0 && format.length <= 32 ? format : defaults.pixelFormat,
	};
}

function showPylon(next: PylonSettings) {
	pylonExposureTimeUs = next.exposureTimeUs;
	pylonGainDb = next.gainDb;
	pylonPixelFormat = PYLON_PIXEL_FORMATS.includes(next.pixelFormat)
		? next.pixelFormat
		: defaultPylonSettings().pixelFormat;
}

async function applyPylonLive(settings: PylonSettings) {
	if (!inTauri() || cameraType !== "pylon") return;
	try {
		await invokeRust("apply_pylon_settings", {
			exposureTimeUs: settings.exposureTimeUs,
			gainDb: settings.gainDb,
			pixelFormat: settings.pixelFormat,
		});
	} catch {
		// Settings stay saved in config even when no Pylon camera is streaming yet.
	}
}

async function persistCameraDriver(
	nextType: CameraDriverType,
	nextPylon: PylonSettings,
) {
	const draft = copyCameraFile();
	if (draft) {
		const cam = objectField(draft.camera);
		cam.type = nextType;
		cam.pylonSettings = nextPylon;
		draft.camera = cam;
		cameraFile = draft;
		cameraFileVersion += 1;
	}
	const version = cameraFileVersion;
	await queueCameraPost(async () => {
		const current = await loadDocument();
		const cam = objectField(current.camera);
		cam.type = nextType;
		cam.pylonSettings = nextPylon;
		current.camera = cam;
		await storeDocument(current);
		if (cameraFileVersion !== version) return;
		cameraFile = current;
		savedCameraType = nextType;
		savedPylon = nextPylon;
	});
}

async function onCameraTypeChange() {
	const nextType: CameraDriverType = cameraType === "pylon" ? "pylon" : "uvc";
	cameraType = nextType;
	const nextPylon = currentPylonSettings();
	cameraModes = [];
	cameraModeDefault = "";
	cameraListNotice = "";
	cameraNotice = "";
	try {
		await persistCameraDriver(nextType, nextPylon);
	} catch (err: unknown) {
		cameraNotice = errorMessage(err, "Could not save camera type");
		return;
	}
	await loadCameraDevices();
	await loadCameraModes();
	postPreviewIndex(Number(cameraIndex), true);
}

async function onPylonSettingChange() {
	const nextPylon = currentPylonSettings();
	showPylon(nextPylon);
	try {
		await persistCameraDriver(cameraType, nextPylon);
		await applyPylonLive(nextPylon);
		postPreviewIndex(Number(cameraIndex), true);
	} catch (err: unknown) {
		cameraNotice = errorMessage(err, "Could not save Pylon settings");
	}
}

async function postCameraSettings(
	applyOnly = false,
	preset?: Omit<CameraSettings, "scale">,
) {
	const body = preset ?? cameraSettingsBody();
	// This form stores the fields. The preview Focus slider is what sets the
	// camera. Brightness and contrast are not applied, so a live change here
	// does not write config.
	if (applyOnly) return { ...body, status: "pass", message: "" };
	const index = Number(body.index);
	if (!Number.isInteger(index) || index < 0 || index > 32) {
		throw new Error("Camera index must be from 0 to 32.");
	}
	if (cameraType === "uvc") {
		if (body.resolution !== "" && !isModeId(body.resolution)) {
			throw new Error("Choose a resolution from the list.");
		}
		if (
			cameraModes.length > 0 &&
			body.resolution !== "" &&
			!cameraModes.some((mode) => mode.id === body.resolution)
		) {
			throw new Error("Choose a resolution from the list.");
		}
	}
	const version = cameraFileVersion;
	const current = await loadDocument();
	const existing = settingsForCamera(objectField(current.camera), index);
	const resolvedResolution =
		cameraType === "pylon" &&
		cameraModes.length > 0 &&
		!cameraModes.some((mode) => mode.id === body.resolution)
			? existing.resolution
			: body.resolution;
	const settings = {
		index,
		resolution: resolvedResolution,
		displayFps: body.displayFps,
		focus: body.focus,
		brightness: body.brightness,
		contrast: body.contrast,
		rotate180: body.rotate180,
		scale: existing.scale,
	};
	// Save belongs to the camera on the form when Save was clicked. A later
	// camera change must not move that record onto the newly selected camera.
	if (Number(cameraIndex) === index) assignActiveCamera(current, settings);
	else {
		rememberActiveCamera(current);
		retainCameraSettings(current, settings);
	}
	const cam = objectField(current.camera);
	cam.type = cameraType;
	const nextPylon = currentPylonSettings();
	cam.pylonSettings = nextPylon;
	current.camera = cam;
	await storeDocument(current);
	if (cameraFileVersion === version) cameraFile = current;
	await applyPylonLive(nextPylon);
	return { ...settings, status: "pass", message: "Saved" };
}

function queueCameraPost(work: () => Promise<void>): Promise<void> {
	const run = cameraPostChain.then(work, work);
	cameraPostChain = run.then(
		() => undefined,
		() => undefined,
	);
	return run;
}

function pushCameraSettings(id: number) {
	void queueCameraPost(async () => {
		if (id !== cameraPushId) return;
		try {
			await postCameraSettings(true);
		} catch (err: unknown) {
			if (id !== cameraPushId) return;
			cameraNotice = errorMessage(err, "Could not apply the camera settings");
		}
	});
}

function rememberSaved() {
	savedCameraType = cameraType;
	savedPylon = currentPylonSettings();
	savedCamera = {
		index: Number(cameraIndex),
		resolution: cameraResolution,
		displayFps: readDisplayFps(cameraDisplayFps),
		focus: focusAuto ? null : cameraFocus,
		brightness: cameraBrightness,
		contrast: cameraContrast,
		rotate180: cameraRotate180,
	};
}

function setCameraFocus(value: number) {
	focusAuto = false;
	cameraFocus = value;
}

function showCamera(next: {
	index: number;
	resolution: string;
	displayFps: number;
	focus: number | null;
	brightness: number;
	contrast: number;
	rotate180?: boolean;
}) {
	cameraIndex = next.index;
	cameraResolution = isModeId(next.resolution) ? next.resolution : "";
	cameraDisplayFps = readDisplayFps(next.displayFps);
	focusAuto = next.focus === null;
	cameraFocus = next.focus === null ? 50 : clampLevel(next.focus);
	cameraBrightness = clampLevel(next.brightness);
	cameraContrast = clampLevel(next.contrast);
	cameraRotate180 = next.rotate180 === true;
	rememberLevels();
	if (!cameraChoices.includes(cameraIndex)) {
		cameraChoices = [...cameraChoices, cameraIndex].sort(
			(left, right) => left - right,
		);
	}
}

async function applyShownCamera(notice: string) {
	cancelCameraApply();
	postPreviewIndex(Number(cameraIndex), true);
	const id = ++cameraPushId;
	await queueCameraPost(async () => {
		if (id !== cameraPushId) return;
		try {
			await postCameraSettings(true);
			if (id !== cameraPushId) return;
			cameraNotice = notice;
		} catch (err: unknown) {
			if (id !== cameraPushId) return;
			cameraNotice = errorMessage(err, "Could not apply the camera settings");
		}
	});
}

function resetCamera() {
	showPylon(defaultPylonSettings());
	showCamera({
		index: Number(cameraIndex),
		resolution: cameraModeDefault,
		displayFps: 15,
		focus: 50,
		brightness: 50,
		contrast: 50,
		rotate180: false,
	});
	void persistResolution(cameraResolution);
	void persistDisplayFps(cameraDisplayFps);
	void persistRotate180(false);
	if (cameraType === "pylon") {
		void persistCameraDriver(cameraType, defaultPylonSettings()).then(() =>
			applyPylonLive(defaultPylonSettings()),
		);
	}
	void applyShownCamera("Reset to defaults.");
}

function cancelCameraEdits() {
	const typeChanged = cameraType !== savedCameraType;
	const rotateChanged = cameraRotate180 !== savedCamera.rotate180;
	cameraType = savedCameraType;
	showPylon(savedPylon);
	showCamera(savedCamera);
	if (rotateChanged) void persistRotate180(savedCamera.rotate180);
	if (typeChanged || cameraType === "pylon") {
		void persistCameraDriver(savedCameraType, savedPylon).then(() =>
			applyPylonLive(savedPylon),
		);
	}
	void applyShownCamera("Restored the last saved settings.");
}

function applyCamera(data: {
	index?: unknown;
	resolution?: unknown;
	displayFps?: unknown;
	focus?: unknown;
	brightness?: unknown;
	contrast?: unknown;
	rotate180?: unknown;
}) {
	const index = Number(data.index);
	if (Number.isInteger(index) && index >= 0 && index <= 32) cameraIndex = index;
	const resolution = typeof data.resolution === "string" ? data.resolution : "";
	cameraResolution = isModeId(resolution) ? resolution : "";
	cameraDisplayFps = readDisplayFps(data.displayFps);
	const parsedFocus = levelValue(data.focus);
	focusAuto = parsedFocus === null;
	cameraFocus = parsedFocus ?? 50;
	cameraBrightness = levelValue(data.brightness) ?? 50;
	cameraContrast = levelValue(data.contrast) ?? 50;
	cameraRotate180 = data.rotate180 === true;
	rememberLevels();
	if (!cameraChoices.includes(cameraIndex)) {
		cameraChoices = [...cameraChoices, cameraIndex].sort(
			(left, right) => left - right,
		);
	}
}

async function loadCameraDevices() {
	cameraListNotice = "";
	try {
		const listed = await invokeRust<unknown>("list_cameras");
		const selected = Number(cameraIndex);
		const found = cameraList(listed);
		if (!found.includes(selected)) found.push(selected);
		found.sort((left, right) => left - right);
		cameraIndex = selected;
		cameraChoices = found;
	} catch (err: unknown) {
		cameraChoices = [cameraIndex];
		cameraListNotice = invokeError(err, "Could not list cameras.");
	}
}

async function loadCameraSettings() {
	cameraNotice = "";
	const version = cameraFileVersion;
	try {
		const config = await loadDocument();
		if (cameraFileVersion === version) {
			cameraFile = config;
			const camera = objectField(config.camera);
			cameraType = readCameraType(camera);
			showPylon(readPylonSettings(camera));
			const index = Number(camera.index);
			const selected =
				Number.isInteger(index) && index >= 0 && index <= 32 ? index : 0;
			showCamera(settingsForCamera(camera, selected));
			rememberSaved();
		}
	} catch (err: unknown) {
		if (cameraFileVersion === version) {
			cameraNotice = invokeError(err, "Could not load the camera settings");
		}
	}
	await loadCameraDevices();
	if (cameraFileVersion !== version) return;
	await loadCameraModes();
	if (cameraFileVersion !== version) return;
	await loadTrainingFolder();
}

async function loadTrainingFolder() {
	trainingNotice = "";
	try {
		const config = await loadDocument();
		const saved =
			typeof config.trainingDir === "string" ? config.trainingDir.trim() : "";
		if (saved) {
			trainingDir = saved;
			return;
		}
		trainingDir = await invokeRust<string>("default_training_folder");
	} catch (err: unknown) {
		if (!trainingDir.trim()) trainingDir = "Documents\\ls-vision\\training";
		trainingNotice = invokeError(err, "Could not load the training folder");
	}
}

async function browseTrainingFolder() {
	trainingNotice = "";
	try {
		const picked = await invokeRust<string>("pick_training_folder");
		if (typeof picked === "string" && picked.trim())
			trainingDir = picked.trim();
	} catch (err: unknown) {
		trainingNotice = invokeError(err, "Could not choose a folder");
	}
}

async function saveTrainingFolder() {
	if (savingTraining) return;
	savingTraining = true;
	trainingNotice = "";
	try {
		const checked = await invokeRust<string>("check_training_folder", {
			path: trainingDir.trim(),
		});
		await queueCameraPost(async () => {
			const config = await loadDocument();
			config.trainingDir = checked;
			cameraFile = await storeDocument(config);
			trainingDir = checked;
			trainingNotice = "Saved.";
		});
	} catch (err: unknown) {
		trainingNotice = invokeError(err, "Could not save the training folder");
	} finally {
		savingTraining = false;
	}
}

function copyCameraFile(): Record<string, unknown> | null {
	if (!cameraFile) return null;
	return JSON.parse(JSON.stringify(cameraFile)) as Record<string, unknown>;
}

function cameraRecord(
	document: Record<string, unknown>,
	index: number,
	patch: Partial<{
		resolution: string;
		displayFps: number;
		rotate180: boolean;
	}>,
): CameraSettings {
	rememberActiveCamera(document);
	const record = settingsForCamera(objectField(document.camera), index);
	if (patch.resolution !== undefined) {
		record.resolution = isModeId(patch.resolution) ? patch.resolution : "";
	}
	if (patch.displayFps !== undefined) {
		record.displayFps = readDisplayFps(patch.displayFps);
	}
	if (patch.rotate180 !== undefined) {
		record.rotate180 = patch.rotate180 === true;
	}
	return record;
}

function stageCameraPatch(
	index: number,
	patch: Partial<{
		resolution: string;
		displayFps: number;
		rotate180: boolean;
	}>,
) {
	const draft = copyCameraFile();
	if (!draft) return;
	const record = cameraRecord(draft, index, patch);
	if (Number(cameraIndex) === index) assignActiveCamera(draft, record);
	else retainCameraSettings(draft, record);
	cameraFile = draft;
	cameraFileVersion += 1;
}

async function persistCamera(
	index: number,
	patch: Partial<{
		resolution: string;
		displayFps: number;
		rotate180: boolean;
	}>,
) {
	stageCameraPatch(index, patch);
	const version = cameraFileVersion;
	await queueCameraPost(async () => {
		const current = await loadDocument();
		const record = cameraRecord(current, index, patch);
		// The dropdown may already show another camera. Keep the patch on this
		// camera, and leave the selected camera's top-level fields alone.
		const selected = Number(cameraIndex) === index;
		if (selected) assignActiveCamera(current, record);
		else retainCameraSettings(current, record);
		await storeDocument(current);
		if (cameraFileVersion !== version) return;
		cameraFile = current;
		if (!selected) return;
		savedCamera = {
			...savedCamera,
			index,
			resolution: record.resolution,
			displayFps: record.displayFps,
			rotate180: record.rotate180,
		};
	});
}

async function persistResolution(resolution: string) {
	await persistCamera(Number(cameraIndex), { resolution });
}

async function persistDisplayFps(displayFps: number) {
	await persistCamera(Number(cameraIndex), { displayFps });
}

async function persistRotate180(rotate180: boolean) {
	await persistCamera(Number(cameraIndex), { rotate180 });
}

function onDisplayFpsChange() {
	cameraDisplayFps = readDisplayFps(cameraDisplayFps);
	postPreviewIndex(Number(cameraIndex), true);
	void persistDisplayFps(cameraDisplayFps);
}

function onRotate180Change() {
	void persistRotate180(cameraRotate180);
}

async function loadCameraModes() {
	const index = Number(cameraIndex);
	try {
		const body = await invokeRust<{
			modes?: CameraMode[];
			default?: string;
		}>("list_camera_modes", { index });
		if (index !== Number(cameraIndex)) return;
		const modes = Array.isArray(body.modes)
			? body.modes.filter(
					(mode) =>
						typeof mode?.id === "string" &&
						isModeId(mode.id) &&
						typeof mode.width === "number" &&
						typeof mode.height === "number" &&
						typeof mode.fps === "number",
				)
			: [];
		cameraModes = modes;
		cameraModeDefault =
			typeof body.default === "string" && isModeId(body.default)
				? body.default
				: (modes[0]?.id ?? "");
		if (
			cameraModeDefault &&
			!modes.some((mode) => mode.id === cameraResolution)
		) {
			cameraResolution = cameraModeDefault;
			await persistResolution(cameraResolution);
		}
	} catch (err: unknown) {
		if (index !== Number(cameraIndex)) return;
		cameraListNotice = invokeError(err, "Could not list camera modes.");
	}
}

async function saveCamera() {
	if (cameraApplyTimer !== null) {
		clearTimeout(cameraApplyTimer);
		cameraApplyTimer = null;
	}
	rememberLevels();
	const id = ++cameraPushId;
	const body = cameraSettingsBody();
	savingCamera = true;
	cameraNotice = "";
	try {
		await queueCameraPost(async () => {
			if (id !== cameraPushId) return;
			const data = await postCameraSettings(false, body);
			if (id !== cameraPushId || Number(cameraIndex) !== body.index) return;
			applyCamera(data);
			rememberSaved();
			cameraIndex = Number(cameraIndex);
			postPreviewIndex(cameraIndex, true);
			cameraNotice =
				typeof data.message === "string" && data.message
					? data.message
					: "Saved";
		});
	} catch (err: unknown) {
		if (id === cameraPushId) {
			cameraNotice = errorMessage(err, "Could not save the camera");
		}
	} finally {
		savingCamera = false;
	}
}

function inTauri(): boolean {
	return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function invokeError(err: unknown, fallback: string): string {
	if (typeof err === "string" && err.trim()) return err;
	return errorMessage(err, fallback);
}

function patchCameraFocus(
	document: Record<string, unknown>,
	nextIndex: number,
	nextFocus: number | null,
) {
	const camera = objectField(document.camera);
	const byIndex = objectField(camera.byIndex);
	const key = String(nextIndex);
	if (Object.hasOwn(byIndex, key)) {
		const record = objectField(byIndex[key]);
		record.focus = nextFocus;
		byIndex[key] = record;
	} else if (Number(camera.index) === nextIndex) {
		const record: Record<string, unknown> = {
			resolution:
				typeof camera.resolution === "string" ? camera.resolution : "",
			displayFps: camera.displayFps,
			focus: nextFocus,
			brightness: camera.brightness,
			contrast: camera.contrast,
		};
		if (Object.hasOwn(camera, "scale")) record.scale = camera.scale;
		if (Object.hasOwn(camera, "rotate180"))
			record.rotate180 = camera.rotate180 === true;
		byIndex[key] = record;
	} else {
		byIndex[key] = { focus: nextFocus };
	}
	if (Number(camera.index) === nextIndex) camera.focus = nextFocus;
	camera.byIndex = byIndex;
	document.camera = camera;
}

function patchCameraExposureGain(
	document: Record<string, unknown>,
	targetIndex: number,
	exposureAbsolute: number,
	gainValue: number,
	pylonUpdate: unknown,
) {
	const camera = objectField(document.camera);
	const byIndex = objectField(camera.byIndex);
	const key = String(targetIndex);
	const record = Object.hasOwn(byIndex, key) ? objectField(byIndex[key]) : {};
	record.exposureAbsolute = exposureAbsolute;
	record.gain = gainValue;
	byIndex[key] = record;
	camera.byIndex = byIndex;
	const pylonObj = objectField(pylonUpdate);
	if (Object.keys(pylonObj).length > 0) {
		const nextPylon = {
			...objectField(camera.pylonSettings),
			...pylonObj,
		};
		camera.pylonSettings = nextPylon;
	} else {
		const nextUvc = objectField(camera.uvcSettings);
		nextUvc.autoExposure = false;
		nextUvc.exposureAbsolute = exposureAbsolute;
		nextUvc.gain = gainValue;
		camera.uvcSettings = nextUvc;
	}
	document.camera = camera;
}

function postPreviewAdmin() {
	const channel = new BroadcastChannel(PREVIEW_CHANNEL);
	channel.postMessage({ admin: unlocked });
	channel.close();
}

function postPreviewMetrology(useSam: boolean) {
	const channel = new BroadcastChannel(PREVIEW_CHANNEL);
	channel.postMessage({ useSam });
	channel.close();
}

function onPreviewMessage(event: MessageEvent) {
	onPreviewFocus(event);
	onPreviewControls(event);
	const data = event.data;
	if (!data || typeof data !== "object" || data.ready !== true) return;
	postPreviewAdmin();
}

function onPreviewControls(event: MessageEvent) {
	const data = event.data;
	if (
		!data ||
		typeof data !== "object" ||
		!("exposureAbsolute" in data) ||
		!("gain" in data)
	)
		return;
	const payload = data as {
		index?: unknown;
		exposureAbsolute?: unknown;
		gain?: unknown;
		pylonSettings?: unknown;
	};
	const targetIndex = Number(payload.index);
	const nextExp = Number(payload.exposureAbsolute);
	const nextGain = Number(payload.gain);
	if (
		!Number.isInteger(targetIndex) ||
		!Number.isInteger(nextExp) ||
		!Number.isFinite(nextGain)
	)
		return;
	const draft = copyCameraFile();
	if (draft) {
		patchCameraExposureGain(
			draft,
			targetIndex,
			nextExp,
			nextGain,
			payload.pylonSettings,
		);
		cameraFile = draft;
		cameraFileVersion += 1;
	}
	if (payload.pylonSettings && typeof payload.pylonSettings === "object") {
		const updated = readPylonSettings({
			pylonSettings: {
				...currentPylonSettings(),
				...(payload.pylonSettings as Record<string, unknown>),
			},
		});
		showPylon(updated);
		savedPylon = updated;
	}
}

function onPreviewFocus(event: MessageEvent) {
	const data = event.data;
	if (!data || typeof data !== "object" || !("focus" in data)) return;
	const payload = data as { index?: unknown; focus?: unknown };
	const nextIndex = Number(payload.index);
	if (!Number.isInteger(nextIndex) || nextIndex !== Number(cameraIndex)) return;
	const cleared = payload.focus === null;
	const nextFocus = Number(payload.focus);
	if (
		!cleared &&
		(!Number.isInteger(nextFocus) || nextFocus < 0 || nextFocus > 100)
	)
		return;
	focusAuto = cleared;
	cameraFocus = cleared ? 50 : nextFocus;
	focusText = String(cameraFocus);
	savedCamera = { ...savedCamera, focus: cleared ? null : nextFocus };
	const draft = copyCameraFile();
	if (draft) {
		patchCameraFocus(draft, nextIndex, cleared ? null : nextFocus);
		cameraFile = draft;
	}
	cameraFileVersion += 1;
}

function postPreviewIndex(index: number, sync = false) {
	const channel = new BroadcastChannel(PREVIEW_CHANNEL);
	channel.postMessage({
		index,
		displayFps: readDisplayFps(cameraDisplayFps),
		admin: unlocked,
		sync,
	});
	channel.close();
}

function onCameraIndexChange() {
	cameraIndex = Number(cameraIndex);
	const next = cameraIndex;
	cameraFileVersion += 1;
	const version = cameraFileVersion;
	const draft = copyCameraFile();
	if (draft) {
		const record = activateCamera(draft, next);
		cameraFile = draft;
		cameraModes = [];
		cameraModeDefault = "";
		showCamera(record);
		rememberSaved();
	}
	postPreviewIndex(next, true);
	void switchToCamera(next, version);
}

async function switchToCamera(next: number, version: number) {
	try {
		await queueCameraPost(async () => {
			if (Number(cameraIndex) !== next) return;
			const current = await loadDocument();
			if (Number(cameraIndex) !== next) return;
			const record = activateCamera(current, next);
			await storeDocument(current);
			if (Number(cameraIndex) !== next || cameraFileVersion !== version) return;
			cameraFile = current;
			showCamera(record);
			rememberSaved();
		});
	} catch (err: unknown) {
		if (Number(cameraIndex) === next) {
			cameraNotice = errorMessage(err, "Could not load the camera settings");
		}
		return;
	}
	if (Number(cameraIndex) !== next) return;
	postPreviewIndex(next, true);
	await loadCameraModes();
}

async function openPreview() {
	previewNotice = "";
	const index = Number(cameraIndex);
	if (!Number.isInteger(index) || index < 0) {
		previewNotice = "Choose a camera first.";
		return;
	}
	const url = `/camera-preview?index=${index}${unlocked ? "&admin=1" : ""}`;
	if (!inTauri()) {
		const popup = window.open(url, PREVIEW_LABEL, "popup,width=800,height=600");
		if (!popup) {
			previewNotice = "The browser blocked the preview window.";
			return;
		}
		previewNotice =
			"Preview opened in a browser window. Always on top is available in the desktop app.";
		return;
	}
	try {
		const { WebviewWindow } = await import("@tauri-apps/api/webviewWindow");
		const existing = await WebviewWindow.getByLabel(PREVIEW_LABEL);
		if (existing) {
			await existing.setAlwaysOnTop(true);
			await existing.setFocus();
			postPreviewIndex(index, true);
			return;
		}
		const preview = new WebviewWindow(PREVIEW_LABEL, {
			url,
			title: `Camera ${index}`,
			width: 800,
			height: 600,
			alwaysOnTop: true,
			resizable: true,
			focus: true,
			center: true,
			devtools: true,
		});
		preview.once("tauri://created", () => {
			postPreviewIndex(index, true);
		});
		preview.once("tauri://error", (event) => {
			const payload = event.payload;
			previewNotice =
				typeof payload === "string" && payload
					? payload
					: "Could not open the camera preview.";
		});
	} catch (err: unknown) {
		previewNotice = errorMessage(err, "Could not open the camera preview.");
	}
}

function onWindowFocus() {
	if (!unlocked || section !== "parts") return;
	void loadPartClasses();
}

onMount(() => {
	previewChannel = new BroadcastChannel(PREVIEW_CHANNEL);
	previewChannel.onmessage = onPreviewMessage;
	window.addEventListener("focus", onWindowFocus);
	void loadInference();
	void loadDinoModel();
	void loadSamStatus();
	if (!unlocked) {
		void loadModel();
		return;
	}
	void loadSource();
	if (section === "camera") void loadCameraSettings();
});

onDestroy(() => {
	stopExtractEvents();
	stopMarkerProgress();
	cancelCameraApply();
	cancelConfidenceSave();
	if (toastTimer) clearTimeout(toastTimer);
	window.removeEventListener("focus", onWindowFocus);
	previewChannel?.close();
	previewChannel = null;
});
</script>

<svelte:head>
	<style>
		html {
			color-scheme: dark;
		}
	</style>
</svelte:head>

<svelte:window on:keydown={onReferencesKey} />

<div class="settings-root flex h-dvh max-h-dvh flex-col overflow-hidden overscroll-none bg-neutral-950 text-neutral-100">
	<header class="flex shrink-0 items-center justify-between gap-3 border-b border-neutral-800 bg-neutral-900 px-4 py-2">
		<div class="flex min-w-0 items-baseline gap-3">
			<h1 class="text-lg font-semibold tracking-tight">Settings</h1>
			<p class="text-xs font-medium uppercase tracking-widest text-neutral-500">Admin</p>
			{#if unlocked && inferenceReady}
				<p
					class="truncate text-xs font-medium uppercase tracking-widest text-neutral-300"
					title={inferenceNotice || undefined}
				>
					Inference {inferenceBackend}
				</p>
			{/if}
		</div>
		<div class="flex items-center gap-2">
			{#if unlocked}
				<button
					type="button"
					class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100"
					on:click={lock}
				>
					Lock
				</button>
			{/if}
			<a
				href="/"
				class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100"
			>
				Operator
			</a>
		</div>
	</header>

	{#if !unlocked}
		<main class="settings-scroll min-h-0 flex-1 overflow-y-auto">
			<div class="mx-auto flex max-w-2xl flex-col gap-4 p-4">
				<section class="flex flex-col gap-3 border border-neutral-700 bg-neutral-900 p-4">
					<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
						Password
						<input
							id="settings-password"
							use:focusOnMount
							type="password"
							autocomplete="off"
							autofocus
							class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
							bind:value={password}
							on:keydown={(event) => event.key === "Enter" && unlock()}
						/>
					</label>
					<button
						type="button"
						class="inline-flex min-h-11 w-fit items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white"
						on:click={unlock}
					>
						Unlock
					</button>
					{#if gateMessage}
						<p class="text-sm font-semibold text-red-400">{gateMessage}</p>
					{/if}
				</section>
			</div>
		</main>
	{:else}
		<div class="flex min-h-0 flex-1">
			<nav
				class="settings-scroll flex w-24 shrink-0 flex-col gap-2 overflow-y-auto border-r border-neutral-800 bg-neutral-900 p-2"
				aria-label="Settings sections"
			>
				<a href="/results" class={sectionOff}>
					<svg
						xmlns="http://www.w3.org/2000/svg"
						viewBox="0 0 24 24"
						class="h-5 w-5"
						fill="none"
						stroke="currentColor"
						stroke-width="2"
						aria-hidden="true"
					>
						<path d="M4 19V10" />
						<path d="M10 19V5" />
						<path d="M16 19v-6" />
						<path d="M22 19H2" />
					</svg>
					Results
				</a>
				<button
					type="button"
					class={section === "camera" ? sectionOn : sectionOff}
					aria-current={section === "camera" ? "page" : undefined}
					on:click={() => selectSection("camera")}
				>
					<svg
						xmlns="http://www.w3.org/2000/svg"
						viewBox="0 0 24 24"
						class="h-5 w-5"
						fill="none"
						stroke="currentColor"
						stroke-width="2"
						aria-hidden="true"
					>
						<path
							d="M14.5 4h-5L7 7H4a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V9a2 2 0 0 0-2-2h-3l-2.5-3z"
						/>
						<circle cx="12" cy="13" r="3" />
					</svg>
					Camera
				</button>
				<button
					type="button"
					class={section === "capture" ? sectionOn : sectionOff}
					aria-current={section === "capture" ? "page" : undefined}
					on:click={() => selectSection("capture")}
				>
					<svg
						xmlns="http://www.w3.org/2000/svg"
						viewBox="0 0 24 24"
						class="h-5 w-5"
						fill="none"
						stroke="currentColor"
						stroke-width="2"
						aria-hidden="true"
					>
						<path d="M4 8V5a1 1 0 0 1 1-1h3" />
						<path d="M16 4h3a1 1 0 0 1 1 1v3" />
						<path d="M20 16v3a1 1 0 0 1-1 1h-3" />
						<path d="M8 20H5a1 1 0 0 1-1-1v-3" />
					</svg>
					Capture
				</button>
				<button
					type="button"
					class={section === "training" ? sectionOn : sectionOff}
					aria-current={section === "training" ? "page" : undefined}
					on:click={() => selectSection("training")}
				>
					<svg
						xmlns="http://www.w3.org/2000/svg"
						viewBox="0 0 24 24"
						class="h-5 w-5"
						fill="none"
						stroke="currentColor"
						stroke-width="2"
						aria-hidden="true"
					>
						<path
							d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"
						/>
					</svg>
					Training
				</button>
				<button
					type="button"
					class={section === "parts" ? sectionOn : sectionOff}
					aria-current={section === "parts" ? "page" : undefined}
					on:click={() => selectSection("parts")}
				>
					<svg
						xmlns="http://www.w3.org/2000/svg"
						viewBox="0 0 24 24"
						class="h-5 w-5"
						fill="none"
						stroke="currentColor"
						stroke-width="2"
						aria-hidden="true"
					>
						<rect x="3" y="3" width="12" height="12" />
						<rect x="9" y="9" width="12" height="12" />
					</svg>
					Parts
				</button>
				<button
					type="button"
					class={section === "database" ? sectionOn : sectionOff}
					aria-current={section === "database" ? "page" : undefined}
					on:click={() => selectSection("database")}
				>
					<svg
						xmlns="http://www.w3.org/2000/svg"
						viewBox="0 0 24 24"
						class="h-5 w-5"
						fill="none"
						stroke="currentColor"
						stroke-width="2"
						aria-hidden="true"
					>
						<ellipse cx="12" cy="5" rx="9" ry="3" />
						<path d="M3 5v6c0 1.7 4 3 9 3s9-1.3 9-3V5" />
						<path d="M3 11v6c0 1.7 4 3 9 3s9-1.3 9-3v-6" />
					</svg>
					Database
				</button>
			</nav>

			<main
				class="settings-scroll min-h-0 flex-1 overflow-y-auto"
				aria-labelledby="settings-section-heading"
			>
				<div class="mx-auto grid w-full max-w-2xl grid-cols-1 items-start gap-4 p-4 xl:max-w-6xl xl:grid-cols-2">
					{#if section === "camera"}
						<h2 id="settings-section-heading" class="text-lg font-semibold tracking-tight xl:col-span-2">
							Camera
						</h2>
						<form
							class="flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4 xl:col-span-2 xl:grid xl:grid-cols-2 xl:items-start"
							on:submit|preventDefault={saveCamera}
						>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Primary camera
								</legend>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Camera type
									<select
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
										bind:value={cameraType}
										on:change={onCameraTypeChange}
									>
										<option value="uvc">UVC</option>
										<option value="pylon">Basler Pylon</option>
									</select>
								</label>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Camera
									<select
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-base font-medium normal-case tracking-normal text-neutral-100"
										bind:value={cameraIndex}
										on:change={onCameraIndexChange}
									>
										{#each cameraChoices as index (index)}
											<option value={index}>{index}</option>
										{/each}
									</select>
								</label>
								{#if cameraType === "pylon"}
									<div class="flex flex-col gap-3 border-t border-neutral-800 pt-3">
										<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
											Exposure time (µs)
											<input
												type="number"
												min="1"
												max="1000000"
												step="100"
												class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-base font-medium normal-case tracking-normal text-neutral-100"
												bind:value={pylonExposureTimeUs}
												on:change={onPylonSettingChange}
											/>
										</label>
										<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
											Gain (dB)
											<input
												type="number"
												min="0"
												max="48"
												step="0.5"
												class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-base font-medium normal-case tracking-normal text-neutral-100"
												bind:value={pylonGainDb}
												on:change={onPylonSettingChange}
											/>
										</label>
										<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
											Pixel format
											<select
												class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-base font-medium normal-case tracking-normal text-neutral-100"
												bind:value={pylonPixelFormat}
												on:change={onPylonSettingChange}
											>
												{#each PYLON_PIXEL_FORMATS as format (format)}
													<option value={format}>{format}</option>
												{/each}
											</select>
										</label>
									</div>
								{/if}
								<p class="text-sm text-neutral-400">
									The operator page opens this camera. A camera that is unplugged at launch is tried again next time. Resolution, display rate, and levels are kept for each camera.
								</p>
								{#if cameraListNotice}
									<p class="text-sm text-neutral-200">{cameraListNotice}</p>
								{/if}
							</fieldset>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Image
								</legend>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Resolution
									<select
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
										bind:value={cameraResolution}
										on:change={() => {
											void persistResolution(cameraResolution);
										}}
									>
										{#if cameraResolution && !cameraModes.some((mode) => mode.id === cameraResolution)}
											<option value={cameraResolution}>{cameraResolution}</option>
										{/if}
										{#each cameraModes as mode (mode.id)}
											<option value={mode.id}>{modeLabel(mode)}</option>
										{/each}
									</select>
								</label>
								<p class="text-sm text-neutral-400">
									The preview reopens in this mode. NV12 is used when the camera lists it.
								</p>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Display FPS
									<select
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
										bind:value={cameraDisplayFps}
										on:change={onDisplayFpsChange}
									>
										{#each DISPLAY_FPS as rate (rate)}
											<option value={rate}>{rate}</option>
										{/each}
									</select>
								</label>
								<p class="text-sm text-neutral-400">
									The preview canvas aims for this rate. The next frame is requested after the previous one is drawn.
								</p>
								<label class="flex items-center gap-3 text-sm font-medium text-neutral-100">
									<input
										type="checkbox"
										class="h-4 w-4 accent-blue-500"
										bind:checked={cameraRotate180}
										on:change={onRotate180Change}
									/>
									Rotate 180°
								</label>
								<div class="divide-y divide-neutral-800 border-y border-neutral-800">
									<div class="flex items-center gap-3 py-1">
										<span class="flex w-36 shrink-0 items-center gap-2 text-sm font-medium normal-case tracking-normal text-neutral-100">
											<svg viewBox="0 0 24 24" class="h-5 w-5 shrink-0" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
												<circle cx="12" cy="12" r="3" />
												<circle cx="12" cy="12" r="7.5" />
											</svg>
											Focus
										</span>
										<button type="button" class="inline-flex h-11 w-8 shrink-0 items-center justify-center text-lg text-neutral-300 hover:text-white" aria-label="Decrease focus" on:click={() => stepLevel(cameraFocus, -1, setCameraFocus, (value) => (focusText = value))}>−</button>
										<input
											type="range"
											class="camera-slider min-w-0 flex-1"
											min="0"
											max="100"
											step="1"
											value={cameraFocus}
											style="--fill: {cameraFocus}%"
											aria-label="Focus"
											on:input={(event) => slideLevel(event.currentTarget.value, cameraFocus, setCameraFocus, (value) => (focusText = value))}
										/>
										<button type="button" class="inline-flex h-11 w-8 shrink-0 items-center justify-center text-lg text-neutral-300 hover:text-white" aria-label="Increase focus" on:click={() => stepLevel(cameraFocus, 1, setCameraFocus, (value) => (focusText = value))}>+</button>
										<input
											type="text"
											inputmode="numeric"
											maxlength="3"
											class="h-9 w-14 shrink-0 border border-neutral-600 bg-neutral-950 text-center font-mono text-sm text-neutral-100"
											aria-label="Focus value"
											value={focusText}
											on:input={(event) => previewDraft(event.currentTarget.value, (value) => (focusText = value), setCameraFocus)}
											on:blur={() => commitDraft(focusText, cameraFocus, setCameraFocus, (value) => (focusText = value))}
											on:keydown={(event) => {
												if (event.key !== "Enter") return;
												event.preventDefault();
												commitDraft(focusText, cameraFocus, setCameraFocus, (value) => (focusText = value));
											}}
										/>
									</div>
									<div class="flex items-center gap-3 py-1">
										<span class="flex w-36 shrink-0 items-center gap-2 text-sm font-medium normal-case tracking-normal text-neutral-100">
											<svg viewBox="0 0 24 24" class="h-5 w-5 shrink-0" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
												<circle cx="12" cy="12" r="3.5" />
												<path d="M12 3v2.5M12 18.5V21M4.9 4.9l1.8 1.8M17.3 17.3l1.8 1.8M3 12h2.5M18.5 12H21M4.9 19.1l1.8-1.8M17.3 6.7l1.8-1.8" />
											</svg>
											Brightness
										</span>
										<button type="button" class="inline-flex h-11 w-8 shrink-0 items-center justify-center text-lg text-neutral-300 hover:text-white" aria-label="Decrease brightness" on:click={() => stepLevel(cameraBrightness, -1, (value) => (cameraBrightness = value), (value) => (brightnessText = value))}>−</button>
										<input
											type="range"
											class="camera-slider min-w-0 flex-1"
											min="0"
											max="100"
											step="1"
											value={cameraBrightness}
											style="--fill: {cameraBrightness}%"
											aria-label="Brightness"
											on:input={(event) => slideLevel(event.currentTarget.value, cameraBrightness, (value) => (cameraBrightness = value), (value) => (brightnessText = value))}
										/>
										<button type="button" class="inline-flex h-11 w-8 shrink-0 items-center justify-center text-lg text-neutral-300 hover:text-white" aria-label="Increase brightness" on:click={() => stepLevel(cameraBrightness, 1, (value) => (cameraBrightness = value), (value) => (brightnessText = value))}>+</button>
										<input
											type="text"
											inputmode="numeric"
											maxlength="3"
											class="h-9 w-14 shrink-0 border border-neutral-600 bg-neutral-950 text-center font-mono text-sm text-neutral-100"
											aria-label="Brightness value"
											value={brightnessText}
											on:input={(event) => previewDraft(event.currentTarget.value, (value) => (brightnessText = value), (value) => (cameraBrightness = value))}
											on:blur={() => commitDraft(brightnessText, cameraBrightness, (value) => (cameraBrightness = value), (value) => (brightnessText = value))}
											on:keydown={(event) => {
												if (event.key !== "Enter") return;
												event.preventDefault();
												commitDraft(brightnessText, cameraBrightness, (value) => (cameraBrightness = value), (value) => (brightnessText = value));
											}}
										/>
									</div>
									<div class="flex items-center gap-3 py-1">
										<span class="flex w-36 shrink-0 items-center gap-2 text-sm font-medium normal-case tracking-normal text-neutral-100">
											<svg viewBox="0 0 24 24" class="h-5 w-5 shrink-0" aria-hidden="true">
												<circle cx="12" cy="12" r="8" fill="none" stroke="currentColor" stroke-width="2" />
												<path d="M12 4a8 8 0 0 0 0 16z" fill="currentColor" />
											</svg>
											Contrast
										</span>
										<button type="button" class="inline-flex h-11 w-8 shrink-0 items-center justify-center text-lg text-neutral-300 hover:text-white" aria-label="Decrease contrast" on:click={() => stepLevel(cameraContrast, -1, (value) => (cameraContrast = value), (value) => (contrastText = value))}>−</button>
										<input
											type="range"
											class="camera-slider min-w-0 flex-1"
											min="0"
											max="100"
											step="1"
											value={cameraContrast}
											style="--fill: {cameraContrast}%"
											aria-label="Contrast"
											on:input={(event) => slideLevel(event.currentTarget.value, cameraContrast, (value) => (cameraContrast = value), (value) => (contrastText = value))}
										/>
										<button type="button" class="inline-flex h-11 w-8 shrink-0 items-center justify-center text-lg text-neutral-300 hover:text-white" aria-label="Increase contrast" on:click={() => stepLevel(cameraContrast, 1, (value) => (cameraContrast = value), (value) => (contrastText = value))}>+</button>
										<input
											type="text"
											inputmode="numeric"
											maxlength="3"
											class="h-9 w-14 shrink-0 border border-neutral-600 bg-neutral-950 text-center font-mono text-sm text-neutral-100"
											aria-label="Contrast value"
											value={contrastText}
											on:input={(event) => previewDraft(event.currentTarget.value, (value) => (contrastText = value), (value) => (cameraContrast = value))}
											on:blur={() => commitDraft(contrastText, cameraContrast, (value) => (cameraContrast = value), (value) => (contrastText = value))}
											on:keydown={(event) => {
												if (event.key !== "Enter") return;
												event.preventDefault();
												commitDraft(contrastText, cameraContrast, (value) => (cameraContrast = value), (value) => (contrastText = value));
											}}
										/>
									</div>
								</div>
								<p class="text-sm text-neutral-400">
									Resolution is sent to this camera. The preview Focus slider sets focus and saves it here. Auto on the preview clears it. Brightness and contrast are saved with the camera. Reset returns the defaults. Cancel returns the last saved settings.
								</p>
							</fieldset>
							<div class="flex flex-wrap items-center gap-2 xl:col-span-2">
								<button
									type="submit"
									class="inline-flex min-h-11 items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									disabled={savingCamera}
								>
									{savingCamera ? "Saving..." : "Save"}
								</button>
								<button
									type="button"
									class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									on:click={resetCamera}
									disabled={savingCamera}
								>
									Reset
								</button>
								<button
									type="button"
									class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									on:click={cancelCameraEdits}
									disabled={savingCamera}
								>
									Cancel
								</button>
								<button
									type="button"
									class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100"
									on:click={openPreview}
								>
									Preview
								</button>
							</div>
							{#if cameraNotice}
								<p class="text-sm text-neutral-200 xl:col-span-2">{cameraNotice}</p>
							{/if}
							{#if previewNotice}
								<p class="text-sm text-neutral-200 xl:col-span-2">{previewNotice}</p>
							{/if}
						</form>
						<form
							class="flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4 xl:col-span-2"
							on:submit|preventDefault={saveTrainingFolder}
						>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Training image folder
								</legend>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Folder
									<input
										type="text"
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-sm font-medium normal-case tracking-normal text-neutral-100"
										bind:value={trainingDir}
										disabled={savingTraining}
										spellcheck="false"
										autocomplete="off"
									/>
								</label>
								<p class="text-sm text-neutral-400">
									Preview snapshots are saved in a dd-mm-yyyy folder here. The default is Documents/ls-vision/training. Save stores this folder.
								</p>
							</fieldset>
							<div class="flex flex-wrap items-center gap-2">
								<button
									type="submit"
									class="inline-flex min-h-11 items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									disabled={savingTraining}
								>
									{savingTraining ? "Saving..." : "Save"}
								</button>
								<button
									type="button"
									class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									on:click={browseTrainingFolder}
									disabled={savingTraining}
								>
									Browse
								</button>
							</div>
							{#if trainingNotice}
								<p class="text-sm text-neutral-200">{trainingNotice}</p>
							{/if}
						</form>
					{:else if section === "capture"}
						<h2 id="settings-section-heading" class="text-lg font-semibold tracking-tight xl:col-span-2">
							Capture
						</h2>
						<div class="contents xl:flex xl:min-w-0 xl:flex-col xl:gap-4">
						<form
							class="order-1 flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4"
							on:submit|preventDefault={saveTestMode}
						>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Test mode
								</legend>
								<label class="flex items-center gap-3 text-sm font-medium text-neutral-100">
									<input
										type="checkbox"
										class="h-5 w-5 accent-blue-500"
										bind:checked={testMode}
										disabled={savingTest}
									/>
									Use an image file after a kit IC loads
								</label>
								<p class="text-sm text-neutral-400">
									When this is on, entering a kit IC and loading its BoM asks for an image file. Detection runs on that file. When it is off, the operator page keeps the camera and barcode flow.
								</p>
								<label class="flex items-center gap-3 text-sm font-medium text-neutral-100">
									<input
										type="checkbox"
										class="h-5 w-5 accent-blue-500"
										bind:checked={skipResultSave}
										disabled={savingTest}
									/>
									Do not save Pass / Fail results.
								</label>
								<p class="text-sm text-neutral-400">
									When this is on, a pass or fail is not written and no snapshot is saved. Turn it off to keep the result and its image.
								</p>
							</fieldset>
							<button
								type="submit"
								class="inline-flex min-h-11 w-fit items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
								disabled={savingTest}
							>
								{savingTest ? "Saving..." : "Save"}
							</button>
							{#if testNotice}
								<p class="text-sm text-neutral-200">{testNotice}</p>
							{/if}
						</form>

						<form
							class="order-3 flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4"
							method="dialog"
							novalidate
							on:submit|preventDefault={saveRoi}
						>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Part detection
								</legend>
								<div class="flex items-center gap-1" role="group" aria-label="Detect slots">
									{#each DETECT_SLOT_NUMBERS as slot (slot)}
										{@const box = roiSlots[slot - 1]}
										{#if box}
											<button
												type="button"
												class="inline-flex h-9 w-9 cursor-pointer items-center justify-center border text-sm font-semibold {slotSquareClass(box)}"
												aria-pressed={box.enabled}
												aria-label="Slot {slot}"
												on:click={() => toggleSavedSlot(slot)}
											>
												{slot}
											</button>
										{:else}
											<span
												class="inline-flex h-9 w-9 cursor-default items-center justify-center border border-neutral-700 bg-neutral-800 text-sm font-semibold text-neutral-500"
												aria-hidden="true"
											>
												{slot}
											</span>
										{/if}
									{/each}
								</div>
								<p class="text-sm text-neutral-400">
									Grey has no box. Green is on. Red is off. A new box starts on.
								</p>
								<label class="flex w-28 flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Slot
									<select
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-base font-medium normal-case tracking-normal text-neutral-100"
										value={roiSlot}
										on:change={onRoiSlotChange}
									>
										<option value=""></option>
										{#each DETECT_SLOT_NUMBERS as slot (slot)}
											<option value={String(slot)}>{slot}</option>
										{/each}
									</select>
								</label>
								<p class="text-sm text-neutral-400">
									{#if !roiSlot}
										No slot selected. With no slots saved, detection uses the full image.
									{:else if roi}
										Slot {roiSlot} uses this region of the image.
									{:else}
										Slot {roiSlot} is unset.
									{/if}
									Use Set ROI on the operator page to draw it.
								</p>
								<div class="grid grid-cols-2 gap-3 sm:grid-cols-4 xl:grid-cols-2">
									<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
										Left
										<input
											type="number"
											class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
											bind:value={roiX}
											min="0"
											max="1"
											step="any"
											disabled={!roiSlot}
										/>
									</label>
									<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
										Top
										<input
											type="number"
											class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
											bind:value={roiY}
											min="0"
											max="1"
											step="any"
											disabled={!roiSlot}
										/>
									</label>
									<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
										Width
										<input
											type="number"
											class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
											bind:value={roiW}
											min="0"
											max="1"
											step="any"
											disabled={!roiSlot}
										/>
									</label>
									<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
										Height
										<input
											type="number"
											class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
											bind:value={roiH}
											min="0"
											max="1"
											step="any"
											disabled={!roiSlot}
										/>
									</label>
								</div>
							</fieldset>
							<div class="flex flex-wrap items-center gap-2">
								<button
									type="submit"
									class="inline-flex min-h-11 items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									disabled={savingRoi || !roiSlot}
								>
									{savingRoi ? "Saving..." : "Save"}
								</button>
								<button
									type="button"
									class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									on:click={clearRoi}
									disabled={savingRoi ||
										!roiSlot ||
										(roi === null &&
											roiX === null &&
											roiY === null &&
											roiW === null &&
											roiH === null)}
								>
									Clear ROI
								</button>
							</div>
							{#if roiNotice}
								<p class="text-sm text-neutral-200">{roiNotice}</p>
							{/if}
						</form>
						</div>

						<div class="contents xl:flex xl:min-w-0 xl:flex-col xl:gap-4">
						<form
							class="order-2 flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4"
							method="dialog"
							novalidate
							on:submit|preventDefault={saveScan}
						>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Barcode scan
								</legend>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Interval (seconds)
									<input
										type="number"
										class="w-28 border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
										bind:value={scanSeconds}
										min="1"
										max="60"
										step="1"
										required
									/>
								</label>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Motion delay (ms)
									<input
										type="number"
										class="w-28 border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
										bind:value={motionDelayMs}
										min="0"
										max="2000"
										step="1"
										required
									/>
								</label>
								<label class="flex items-center gap-3 text-sm font-medium text-neutral-100">
									<input
										type="checkbox"
										class="h-5 w-5 accent-blue-500"
										bind:checked={barcodeScanDisabled}
										disabled={savingScan}
									/>
									Disable
								</label>
								<label class="flex items-center gap-3 text-sm font-medium text-neutral-100">
									<input
										type="checkbox"
										class="h-5 w-5 accent-blue-500"
										bind:checked={mixedKits}
										disabled={savingScan}
									/>
									Mixed kits
								</label>
								<p class="text-sm text-neutral-400">
									How often the live feed checks for a barcode. The default is 8 seconds.
									Disable stops the camera barcode read. The operator page then focuses the job card field so a code can be typed. Enter loads that job card and runs detection.
									Motion delay is how long detection waits after a barcode or a typed job card is accepted. The default is 400. The frozen frame stays as it is.
									Mixed kits off requires every kit on the bench to share the same kit IC. Turn Mixed kits on to pull and check each slot's own BoM from its barcode ROI.
								</p>
							</fieldset>
							<button
								type="submit"
								class="inline-flex min-h-11 w-fit items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
								disabled={savingScan}
							>
								{savingScan ? "Saving..." : "Save"}
							</button>
							{#if scanNotice}
								<p class="text-sm text-neutral-200">{scanNotice}</p>
							{/if}
						</form>

						<form
							class="order-4 flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4"
							method="dialog"
							novalidate
							on:submit|preventDefault={saveBarcodeRoi}
						>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Barcode
								</legend>
								<div class="flex items-center gap-1" role="group" aria-label="Barcode slots">
									{#each BARCODE_SLOT_NUMBERS as slot (slot)}
										{@const box = barcodeSlots[slot - 1]}
										<button
											type="button"
											class="inline-flex h-9 w-9 cursor-pointer items-center justify-center border text-sm font-semibold {barcodeSlotSquareClass(
												slot,
												box,
												Number(barcodeSlot) === slot,
											)}"
											aria-pressed={Number(barcodeSlot) === slot}
											aria-label="Barcode slot {slot}"
											on:click={() => selectBarcodeSlot(slot)}
										>
											{slot}
										</button>
									{/each}
								</div>
								<p class="text-sm text-neutral-400">
									Green is slot 1 (trigger). Cyan is slots 2–6. Grey is unset (slots 2–6 fall back to slot 1).
								</p>
								<label class="flex w-28 flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Slot
									<select
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-base font-medium normal-case tracking-normal text-neutral-100"
										value={barcodeSlot}
										on:change={onBarcodeSlotChange}
									>
										{#each BARCODE_SLOT_NUMBERS as slot (slot)}
											<option value={String(slot)}>{slot}</option>
										{/each}
									</select>
								</label>
								<p class="text-sm text-neutral-400">
									{#if Number(barcodeSlot) === 1}
										{#if barcodeRoi}
											Slot 1 triggers detection and full-frame ` mode from this region.
										{:else}
											Slot 1 has no region saved. Trigger decode uses the full frame.
										{/if}
									{:else if barcodeRoi}
										Slot {barcodeSlot} reads its job card inside detection ROI {barcodeSlot}.
									{:else}
										Slot {barcodeSlot} is unset and falls back to slot 1. Slots 2–6 must stay inside their matching detection ROI.
									{/if}
									On the operator page, pick a slot and use Set barcode ROI to draw it on the live feed.
								</p>
								<div class="grid grid-cols-2 gap-3 sm:grid-cols-4 xl:grid-cols-2">
									<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
										Left
										<input
											type="number"
											class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
											bind:value={barcodeX}
											min="0"
											max="1"
											step="any"
										/>
									</label>
									<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
										Top
										<input
											type="number"
											class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
											bind:value={barcodeY}
											min="0"
											max="1"
											step="any"
										/>
									</label>
									<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
										Width
										<input
											type="number"
											class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
											bind:value={barcodeW}
											min="0"
											max="1"
											step="any"
										/>
									</label>
									<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
										Height
										<input
											type="number"
											class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
											bind:value={barcodeH}
											min="0"
											max="1"
											step="any"
										/>
									</label>
								</div>
							</fieldset>
							<div class="flex flex-wrap items-center gap-2">
								<button
									type="submit"
									class="inline-flex min-h-11 items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									disabled={savingBarcodeRoi}
								>
									{savingBarcodeRoi ? "Saving..." : "Save"}
								</button>
								<button
									type="button"
									class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									on:click={clearBarcodeRoi}
									disabled={savingBarcodeRoi ||
										(barcodeRoi === null &&
											barcodeX === null &&
											barcodeY === null &&
											barcodeW === null &&
											barcodeH === null)}
								>
									Clear barcode ROI
								</button>
							</div>
							{#if barcodeNotice}
								<p class="text-sm text-neutral-200">{barcodeNotice}</p>
							{/if}
						</form>
						</div>

						<form
							class="order-5 flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4 xl:col-span-2"
							on:submit|preventDefault={saveMetrology}
						>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Metrology
								</legend>
								<label class="flex items-center gap-3 text-sm font-medium text-neutral-100">
									<input
										type="checkbox"
										class="h-5 w-5 accent-blue-500"
										bind:checked={metrologyOn}
										disabled={savingMetrology}
									/>
									Enable metrology
								</label>
								<p class="text-sm text-neutral-400">
									After a catalogue match, measure the part length and diameter on the full-resolution frame. A mismatch is shown on the overlay. Pass and fail stay the same. This needs a camera scale.
								</p>
								{#if metrologyOn}
									<div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
										<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
											Margin %
											<input
												type="number"
												class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
												bind:value={metrologyMargin}
												min="0"
												max="100"
												step="any"
												disabled={savingMetrology}
											/>
										</label>
										<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
											Threshold mode
											<select
												class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
												bind:value={metrologyMode}
												disabled={savingMetrology}
											>
												<option value="otsu">Otsu</option>
												<option value="fixed">Fixed</option>
											</select>
										</label>
										<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
											Fixed threshold
											<input
												type="number"
												class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100 disabled:text-neutral-500"
												bind:value={metrologyFixed}
												min="0"
												max="255"
												step="1"
												disabled={savingMetrology || metrologyMode !== "fixed"}
											/>
										</label>
										<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
											Min contour area px
											<input
												type="number"
												class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
												bind:value={metrologyMinArea}
												min="0"
												step="1"
												disabled={savingMetrology}
											/>
										</label>
										<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
											Length tolerance mm
											<input
												type="number"
												class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
												bind:value={metrologyLengthTol}
												min="0"
												step="any"
												disabled={savingMetrology}
											/>
										</label>
										<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
											Diameter tolerance mm
											<input
												type="number"
												class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
												bind:value={metrologyDiameterTol}
												min="0"
												step="any"
												disabled={savingMetrology}
											/>
										</label>
									</div>
									<label
										class="flex items-center gap-3 text-sm font-medium {samAvailable
											? 'text-neutral-100'
											: 'cursor-not-allowed text-neutral-500'}"
									>
										<input
											type="checkbox"
											class="h-5 w-5 accent-blue-500 disabled:opacity-50"
											checked={samAvailable && metrologyUseSam}
											disabled={savingMetrology || !samAvailable}
											on:change={(event) => {
												if (samAvailable) {
													metrologyUseSam = event.currentTarget.checked;
												}
											}}
										/>
										Use SAM outline for metrology
									</label>
									{#if samAvailable}
										<div class="grid grid-cols-2 gap-3 sm:grid-cols-3">
											<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
												Mask threshold
												<input
													type="number"
													class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100 disabled:text-neutral-500"
													bind:value={metrologySamThreshold}
													min="-10"
													max="10"
													step="0.1"
													disabled={savingMetrology || !metrologyUseSam}
												/>
											</label>
											<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
												Contour epsilon
												<input
													type="number"
													class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100 disabled:text-neutral-500"
													bind:value={metrologySamEpsilon}
													min="0"
													max="0.1"
													step="0.001"
													disabled={savingMetrology || !metrologyUseSam}
												/>
											</label>
										</div>
									{/if}
								{/if}
							</fieldset>
							<button
								type="submit"
								class="inline-flex min-h-11 w-fit items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
								disabled={savingMetrology}
							>
								{savingMetrology ? "Saving..." : "Save"}
							</button>
							{#if metrologyNotice}
								<p class="text-sm text-neutral-200">{metrologyNotice}</p>
							{/if}
						</form>
					{:else if section === "training"}
						<h2 id="settings-section-heading" class="text-lg font-semibold tracking-tight xl:col-span-2">
							Training
						</h2>
						<div class="flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4">
						<form
							class="flex flex-col gap-4"
							on:submit|preventDefault={saveModel}
						>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Model
								</legend>
								<p class="text-sm text-neutral-200">
									Chosen file
									<span class="font-mono text-neutral-100">{modelActive}</span>.
								</p>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									File
									<select
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-base font-medium normal-case tracking-normal text-neutral-100 disabled:text-neutral-500"
										bind:value={modelName}
										disabled={savingModel || updatingModel || modelFiles.length === 0}
									>
										{#each modelFiles as file (file)}
											<option value={file}>{file}</option>
										{/each}
									</select>
								</label>
								<p class="text-sm text-neutral-400">
									Models are stored in the app data models folder. Update model copies an .onnx file over the selected .onnx name, or over best.onnx. The next detection loads that file.
								</p>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Decoder
									<select
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
										bind:value={detector}
										on:change={onDetectorChange}
									>
										{#each DETECTOR_OPTIONS as option (option.value)}
											<option value={option.value}>{option.label}</option>
										{/each}
									</select>
								</label>
								<p class="text-sm text-neutral-400">
									Auto reads the file name and the ONNX outputs. YOLO and RF-DETR force that decoder. The next detection uses the saved choice.
								</p>
								{#if detectorNotice}
									<p class="text-sm text-neutral-200">{detectorNotice}</p>
								{/if}
								<div class="flex items-center gap-3">
									<span class="w-28 shrink-0 text-sm font-medium normal-case tracking-normal text-neutral-100">
										Confidence
									</span>
									<button
										type="button"
										class="inline-flex h-11 w-8 shrink-0 items-center justify-center text-lg text-neutral-300 hover:text-white"
										aria-label="Decrease confidence"
										on:click={() => stepConfidence(-0.01)}
									>−</button>
									<input
										type="range"
										class="camera-slider min-w-0 flex-1"
										min={CONFIDENCE_MIN}
										max={CONFIDENCE_MAX}
										step="0.01"
										value={confidence}
										style="--fill: {confidenceFill()}%"
										aria-label="Confidence threshold"
										on:input={(event) => slideConfidence(event.currentTarget.value)}
									/>
									<button
										type="button"
										class="inline-flex h-11 w-8 shrink-0 items-center justify-center text-lg text-neutral-300 hover:text-white"
										aria-label="Increase confidence"
										on:click={() => stepConfidence(0.01)}
									>+</button>
									<input
										type="text"
										inputmode="decimal"
										class="h-9 w-16 shrink-0 border border-neutral-600 bg-neutral-950 text-center font-mono text-sm text-neutral-100"
										aria-label="Confidence value"
										value={confidenceText}
										on:input={(event) => previewConfidence(event.currentTarget.value)}
										on:blur={commitConfidence}
										on:keydown={(event) => {
											if (event.key !== "Enter") return;
											event.preventDefault();
											commitConfidence();
										}}
									/>
								</div>
								<p class="text-sm text-neutral-200">
									Current value <span class="font-mono text-neutral-100">{confidence.toFixed(2)}</span>
								</p>
								<p class="text-sm text-neutral-400">
									Boxes at or below this score are dropped. Range 0.15 to 0.80. The next detection uses the saved value.
								</p>
								{#if confidenceNotice}
									<p class="text-sm text-neutral-200">{confidenceNotice}</p>
								{/if}
								<div class="flex items-center gap-3">
									<span class="w-28 shrink-0 text-sm font-medium normal-case tracking-normal text-neutral-100">
										Match
									</span>
									<button
										type="button"
										class="inline-flex h-11 w-8 shrink-0 items-center justify-center text-lg text-neutral-300 hover:text-white"
										aria-label="Decrease match threshold"
										on:click={() => stepMatch(-0.01)}
									>−</button>
									<input
										type="range"
										class="camera-slider min-w-0 flex-1"
										min={MATCH_MIN}
										max={MATCH_MAX}
										step="0.01"
										value={matchThreshold}
										style="--fill: {matchFill()}%"
										aria-label="Match threshold"
										on:input={(event) => slideMatch(event.currentTarget.value)}
									/>
									<button
										type="button"
										class="inline-flex h-11 w-8 shrink-0 items-center justify-center text-lg text-neutral-300 hover:text-white"
										aria-label="Increase match threshold"
										on:click={() => stepMatch(0.01)}
									>+</button>
									<input
										type="text"
										inputmode="decimal"
										class="h-9 w-16 shrink-0 border border-neutral-600 bg-neutral-950 text-center font-mono text-sm text-neutral-100"
										aria-label="Match threshold value"
										value={matchText}
										on:input={(event) => previewMatch(event.currentTarget.value)}
										on:blur={commitMatch}
										on:keydown={(event) => {
											if (event.key !== "Enter") return;
											event.preventDefault();
											commitMatch();
										}}
									/>
								</div>
								<p class="text-sm text-neutral-200">
									Current value <span class="font-mono text-neutral-100">{matchThreshold.toFixed(2)}</span>
								</p>
								<p class="text-sm text-neutral-400">
									A catalogue match counts toward the BoM only when its score is above this value. The same score decides a wrong part against the whole catalogue. Range 0.50 to 0.95.
								</p>
								{#if matchNotice}
									<p class="text-sm text-neutral-200">{matchNotice}</p>
								{/if}
								<label class="flex items-center gap-3 text-sm font-medium text-neutral-100">
									<input
										type="checkbox"
										class="h-5 w-5 accent-blue-500"
										checked={catalogDebug}
										on:change={onCatalogDebugChange}
									/>
									Debug catalogue candidates
								</label>
								<p class="text-sm text-neutral-400">
									When this is on, each detection includes the top three global catalogue candidates.
								</p>
								{#if catalogDebugNotice}
									<p class="text-sm text-neutral-200">{catalogDebugNotice}</p>
								{/if}
								<label
									class="flex items-center gap-3 text-sm font-medium text-neutral-100"
									for="dino-top-n"
								>
									DINOv2 matches
									<input
										id="dino-top-n"
										type="number"
										min={DINO_TOP_MIN}
										max={DINO_TOP_MAX}
										step="1"
										class="h-9 w-16 border border-neutral-600 bg-neutral-950 text-center font-mono text-sm text-neutral-100"
										aria-label="DINOv2 matches"
										value={dinoTopText}
										on:input={(event) => {
											dinoTopText = event.currentTarget.value;
										}}
										on:change={commitDinoTop}
										on:blur={commitDinoTop}
									/>
								</label>
								<p class="text-sm text-neutral-400">
									Preview Detect lists this many closest catalogue descriptions under each RF-DETR box. Default 3. Range 1 to 8. The operator inspection is unchanged.
								</p>
								{#if dinoTopNotice}
									<p class="text-sm text-neutral-200">{dinoTopNotice}</p>
								{/if}
							</fieldset>
							<div class="flex flex-wrap items-center gap-2">
								<button
									type="submit"
									class="inline-flex min-h-11 w-fit items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									disabled={savingModel ||
										updatingModel ||
										modelFiles.length === 0 ||
										!modelName}
								>
									{savingModel ? "Saving..." : "Save"}
								</button>
								<button
									type="button"
									class="inline-flex min-h-11 w-fit items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									on:click={updateModel}
									disabled={savingModel || updatingModel}
								>
									{updatingModel ? "Updating..." : "Update model"}
								</button>
								{#if modelsFolder}
									<button
										type="button"
										class="inline-flex min-h-11 min-w-0 max-w-full items-center break-all text-left font-mono text-sm text-blue-300 underline decoration-blue-400 underline-offset-2 hover:text-white"
										aria-label="Open the models folder"
										on:click={openModelsFolder}
									>
										{modelsFolder}
									</button>
								{/if}
							</div>
							{#if modelNotice}
								<p class="break-all text-sm {modelNoticeClass(modelNotice)}">{modelNotice}</p>
							{/if}
						</form>
						<details class="border-t border-neutral-800 pt-3">
							<summary class="cursor-pointer select-none text-[11px] font-semibold uppercase tracking-widest text-neutral-300 hover:text-white">
								From Marker
							</summary>
							<form
								class="mt-3 flex flex-col gap-3"
								on:submit|preventDefault={listMarkerModels}
							>
								<div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
									<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
										Base URL
										<input
											type="url"
											class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-sm font-medium normal-case tracking-normal text-neutral-100"
											bind:value={markerBaseUrl}
											on:input={() => {
												markerSettingsGeneration += 1;
												markerError = "";
											}}
											placeholder={DEFAULT_MARKER_URL}
											autocomplete="off"
											spellcheck="false"
										/>
									</label>
									<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
										Key
										<input
											type="text"
											class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-sm font-medium normal-case tracking-normal text-neutral-100"
											bind:value={markerKey}
											on:input={() => {
												markerSettingsGeneration += 1;
												markerError = "";
											}}
											autocomplete="off"
											spellcheck="false"
										/>
									</label>
								</div>
								<div class="flex flex-wrap items-center gap-2">
									<button
										type="submit"
										class="inline-flex min-h-11 w-fit items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
										disabled={markerLoading ||
											Boolean(markerDownloading) ||
											savingModel ||
											updatingModel}
									>
										{markerLoading ? "Loading..." : "List models"}
									</button>
								</div>
								{#if markerError && !markerModalOpen}
									<p class="text-sm text-red-300">{markerError}</p>
								{/if}
							</form>
						</details>
						</div>
						<div class="contents xl:flex xl:min-w-0 xl:flex-col xl:gap-4">
						<form
							class="flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4"
							on:submit|preventDefault={() => undefined}
						>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Inference
								</legend>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Inference EP
									<select
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100 disabled:text-neutral-500"
										bind:value={inferenceEp}
										on:change={onInferenceChange}
										disabled={savingInference}
									>
										{#each inferenceProviders as provider (provider)}
											<option value={provider}>{inferenceLabel(provider)}</option>
										{/each}
									</select>
								</label>
								<p class="text-sm text-neutral-200">
									Active: {inferenceReady ? inferenceBackend : "Checking..."}
								</p>
								<p class="text-sm text-neutral-400">
									CPU is always listed. DirectML and CUDA are listed only when this PC can run them.
								</p>
								<label class="flex items-center gap-3 text-sm font-medium text-neutral-100">
									<input
										type="checkbox"
										class="h-5 w-5 accent-blue-500"
										checked={useOpenVino}
										on:change={onOpenVinoChange}
										disabled={savingInference || !inferenceReady}
									/>
									Use OpenVINO (Arc)
								</label>
								<p class="text-sm text-neutral-400">
									Loads the same ONNX files through the OpenVINO plugin on Arc. If the plugin is missing or does not start, detection keeps the Inference EP above and the status line says so.
								</p>
								<button
									type="button"
									class="inline-flex min-h-11 w-fit items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									on:click={runBenchmark}
									disabled={benchmarking || savingInference || !inferenceReady}
								>
									{benchmarking ? "Benchmarking..." : "Benchmark detect"}
								</button>
								{#if benchmarkText}
									<pre
										class="select-all whitespace-pre-wrap font-mono text-sm leading-6 text-neutral-100"
										title="Click to select"
									>{benchmarkText}</pre>
								{/if}
							</fieldset>
							{#if inferenceNotice}
								<p class="text-sm text-neutral-200">{inferenceNotice}</p>
							{/if}
						</form>
						<form
							class="flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4"
							on:submit|preventDefault={() => undefined}
						>
							<fieldset class="flex flex-col gap-3">
								<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									DINOv2
								</legend>
								<p class="text-sm text-neutral-200">
									Current model
									<span class="font-mono text-neutral-100">{dinoFileName(dinoModel)}</span>
								</p>
								<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
									Model
									<select
										class="border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-base font-medium normal-case tracking-normal text-neutral-100 disabled:text-neutral-500"
										bind:value={dinoModel}
										on:change={onDinoModelChange}
										disabled={savingDinoModel}
										aria-label="DINOv2 model"
									>
										<option value={DINO_MODEL_S}>dinov2_vits14_reg.onnx</option>
										<option value={DINO_MODEL_B}>dinov2_vitb14_reg.onnx</option>
									</select>
								</label>
								<p class="text-sm text-neutral-400">
									ViT-S/14 reg is the default. A missing value uses that file. Changing the model reloads the matcher. Catalogue embeddings from the other model are marked stale, and the next extract replaces them. S vectors are 384 long and B vectors are 768 long.
								</p>
								{#if dinoEmbeddingsStale}
									<p class="text-sm text-neutral-200">
										Catalogue embeddings are marked stale. The next extract uses this model.
									</p>
								{/if}
								{#if dinoModelNotice}
									<p class="text-sm text-neutral-200">{dinoModelNotice}</p>
								{/if}
							</fieldset>
						</form>
						</div>
					{:else if section === "parts"}
						<h2 id="settings-section-heading" class="text-lg font-semibold tracking-tight xl:col-span-2">
							Parts
						</h2>
						<div class="flex flex-col items-start gap-2 border border-neutral-700 bg-neutral-900 p-4 xl:col-span-2">
							<button
								type="button"
								class="inline-flex min-h-11 w-fit items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
								on:click={updateReferences}
								disabled={updatingReferences}
							>
								{updatingReferences ? "Updating..." : "Update references"}
							</button>
							{#if updatingReferences || extractTotal > 0}
								<div class="w-full max-w-md">
									<p class="text-sm text-neutral-200">
										{#if extractTotal > 0}
											{extractIc ? `Extracting ${extractIc}` : "Extracting catalogue"}
											({extractDone} / {extractTotal})
										{:else}
											Reading catalogue
										{/if}
									</p>
									<div
										class="mt-1 h-2 w-full bg-neutral-800"
										role="progressbar"
										aria-valuemin="0"
										aria-valuemax={extractTotal > 0 ? extractTotal : 1}
										aria-valuenow={extractDone}
										aria-label="Catalogue extract"
									>
										<div class="h-2 bg-blue-500" style:width="{extractRatio}%"></div>
									</div>
								</div>
							{/if}
							<label class="flex items-center gap-3 text-sm font-medium text-neutral-100">
								<input
									type="checkbox"
									class="h-5 w-5 accent-blue-500"
									bind:checked={replaceCatalogue}
									disabled={updatingReferences}
								/>
								Fully replace catalogue
							</label>
							<button
								type="button"
								class="inline-flex min-h-11 w-fit items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
								on:click={openReferences}
								disabled={updatingReferences}
							>
								View references
							</button>
							{#if catalogueWarnings.length > 0}
								<div
									class="w-full max-w-2xl border border-amber-700/70 bg-amber-950/40 px-3 py-2 text-xs text-amber-200"
									role="status"
								>
									<p class="font-semibold text-amber-100">
										Metrology rule warnings ({catalogueWarnings.length}) — using generic measurement fallback:
									</p>
									<ul class="mt-1 list-disc space-y-0.5 pl-4">
										{#each catalogueWarnings.slice(0, 8) as warning}
											<li>{warning}</li>
										{/each}
										{#if catalogueWarnings.length > 8}
											<li>...and {catalogueWarnings.length - 8} more (see log)</li>
										{/if}
									</ul>
								</div>
							{/if}
							<p class="text-sm text-neutral-400">
								Opens a .tar catalogue. Each JPEG in crops/ is embedded with DINOv2 and saved on this PC. Item codes in the tar are added or updated. Parts and crops already on this PC are kept, including ones an admin added. Fully replace catalogue removes anything that is not in the tar, after a confirmation. The page shows which item code is being extracted and how many crops are done. If a class has more crops than its limit, that list appears after catalogue.json has been written. Truncate removes the extra crops. Keep all raises the limit. A failed write shows the error and does not offer that choice. The checkbox applies to the next import only and is not saved.
							</p>
						</div>
						<h3 class="text-base font-semibold tracking-tight xl:col-span-2">Part rules</h3>
						<form
							class="flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4 xl:col-span-2"
							on:submit|preventDefault={savePartRules}
						>
							<p class="text-sm text-neutral-400">
								After detection, a parent box is renamed to the result IC when its rule matches. Parent and child are chosen from the active model's class list. Contains matches when the child box center lies inside the parent, including the edge. No child matches when that center is absent. A blank child on no child means any class inside the parent. Rules run from top to bottom and the first match wins. Child boxes keep the class the model gave them. An empty list leaves every class unchanged.
							</p>
							{#if !partClassesReady}
								<p class="text-sm text-neutral-400">Loading classes...</p>
							{:else if partClasses.length === 0}
								<p class="text-sm text-neutral-400">{partClassMessage}</p>
							{/if}
							<div class="overflow-x-auto">
								<table class="w-full min-w-[44rem] border-collapse text-left">
									<thead>
										<tr class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
											<th class="px-2 py-2" scope="col">Parent class</th>
											<th class="px-2 py-2" scope="col">Child class</th>
											<th class="px-2 py-2" scope="col">Condition</th>
											<th class="px-2 py-2" scope="col">Result IC</th>
											<th class="px-2 py-2" scope="col">Actions</th>
										</tr>
									</thead>
									<tbody>
										{#each partRules as rule, index (rule.id)}
											<tr class="border-t border-neutral-800">
												<td class="px-2 py-2">
													<ClassPicker
														bind:value={rule.parent}
														classes={partClasses}
														label={`Parent class for rule ${index + 1}`}
														disabled={savingParts ||
															!partClassesReady ||
															partClasses.length === 0}
													/>
												</td>
												<td class="px-2 py-2">
													<ClassPicker
														bind:value={rule.child}
														classes={partClasses}
														label={`Child class for rule ${index + 1}`}
														allowEmpty={rule.condition === "no-child"}
														disabled={savingParts ||
															!partClassesReady ||
															partClasses.length === 0}
													/>
												</td>
												<td class="px-2 py-2">
													<select
														class="w-full border border-neutral-600 bg-neutral-950 px-2 py-2 text-sm text-neutral-100"
														bind:value={rule.condition}
														aria-label={`Condition for rule ${index + 1}`}
													>
														<option value="contains">contains</option>
														<option value="no-child">no child</option>
													</select>
												</td>
												<td class="px-2 py-2">
													<input
														class="w-full min-w-28 border border-neutral-600 bg-neutral-950 px-2 py-2 font-mono text-sm text-neutral-100"
														bind:value={rule.result}
														aria-label={`Result IC for rule ${index + 1}`}
														maxlength={PART_LABEL_LIMIT}
														autocomplete="off"
													/>
												</td>
												<td class="px-2 py-2">
													<div class="flex flex-wrap gap-1">
														<button
															type="button"
															class="inline-flex min-h-9 items-center border border-neutral-600 bg-neutral-800 px-2 text-sm font-semibold text-neutral-100 disabled:border-neutral-800 disabled:text-neutral-600"
															on:click={() => movePartRule(rule.id, -1)}
															disabled={index === 0 || savingParts}
														>
															Up
														</button>
														<button
															type="button"
															class="inline-flex min-h-9 items-center border border-neutral-600 bg-neutral-800 px-2 text-sm font-semibold text-neutral-100 disabled:border-neutral-800 disabled:text-neutral-600"
															on:click={() => movePartRule(rule.id, 1)}
															disabled={index === partRules.length - 1 || savingParts}
														>
															Down
														</button>
														<button
															type="button"
															class="inline-flex min-h-9 items-center border border-neutral-600 bg-neutral-800 px-2 text-sm font-semibold text-neutral-100 disabled:border-neutral-800 disabled:text-neutral-600"
															on:click={() => removePartRule(rule.id)}
															disabled={savingParts}
														>
															Remove
														</button>
													</div>
												</td>
											</tr>
										{/each}
									</tbody>
								</table>
							</div>
							{#if partRules.length === 0}
								<p class="text-sm text-neutral-400">
									No rules. Detected classes stay as the model named them.
								</p>
							{/if}
							<div class="flex flex-wrap items-center gap-2">
								<button
									type="button"
									class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-700 disabled:text-neutral-500"
									on:click={addPartRule}
									disabled={savingParts || partRules.length >= PART_RULE_LIMIT}
								>
									Add rule
								</button>
								<button
									type="submit"
									class="inline-flex min-h-11 items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									disabled={savingParts}
								>
									{savingParts ? "Saving..." : "Save"}
								</button>
							</div>
							{#if partNotice}
								<p class="text-sm text-neutral-200">{partNotice}</p>
							{/if}
						</form>
					{:else}
						<DatabaseSection
							bind:source
							bind:auth
							bind:mssql
							bind:mssqlPassword
							bind:apiBaseUrl
							bind:apiPath
							bind:apiKey
							bind:apiDescriptionPath
							bind:resultsPath
							{saving}
							{notice}
							bind:erpName
							bind:erpUrl
							{savingErp}
							{erpNotice}
							onSaveSource={saveSource}
							onAuthChange={onAuthChange}
							onSaveErp={saveErp}
						/>
					{/if}
				</div>
			</main>
		</div>
	{/if}
</div>

{#if catalogueOpen}
	<ReferencesModal
		epoch={catalogueEpoch}
		verifyPassword={(value) => value === DEV_PASSWORD}
		on:close={closeReferences}
	/>
{/if}

<CatalogueImportModals
	{replaceWarningOpen}
	bind:replaceCancel
	onCancelReplace={cancelReplaceCatalogue}
	onConfirmReplace={confirmReplaceCatalogue}
	{cropPrompt}
	{cropChoices}
	{cropBusy}
	{choicesReady}
	bind:cropCancel
	onChooseAllCrops={chooseAllCrops}
	onChooseCrop={chooseCrop}
	onCancelCropLimits={cancelCropLimits}
	onConfirmCropLimits={confirmCropLimits}
/>

<MarkerModelsModal
	open={markerModalOpen}
	baseUrl={markerBaseUrl.trim() || DEFAULT_MARKER_URL}
	models={markerModels}
	activeModel={modelActive}
	localFiles={modelFiles}
	loading={markerLoading}
	downloadingName={markerDownloading}
	downloadDone={markerDownloadDone}
	downloadTotal={markerDownloadTotal}
	error={markerModalError}
	onRefresh={listMarkerModels}
	onSelect={downloadMarkerModel}
	onClose={closeMarkerModal}
/>

{#if toastText}
	<div
		class="fixed bottom-4 right-4 z-[60] max-w-sm border px-4 py-3 text-sm shadow-lg {toastClass(toastKind)}"
		role="status"
	>
		{toastText}
	</div>
{/if}

<style>
	.settings-root {
		color-scheme: dark;
	}

	.settings-scroll {
		color-scheme: dark;
		scrollbar-color: #a3a3a3 #171717;
		scrollbar-width: auto;
	}

	.settings-scroll::-webkit-scrollbar {
		width: 12px;
		height: 12px;
	}

	.settings-scroll::-webkit-scrollbar-track {
		background: #171717;
	}

	.settings-scroll::-webkit-scrollbar-thumb {
		background: #a3a3a3;
		border: 2px solid #171717;
	}

	.settings-scroll::-webkit-scrollbar-thumb:hover {
		background: #d4d4d4;
	}

	.settings-scroll::-webkit-scrollbar-corner {
		background: #171717;
	}

	.camera-slider {
		-webkit-appearance: none;
		appearance: none;
		height: 18px;
		background: transparent;
		cursor: pointer;
	}

	.camera-slider::-webkit-slider-runnable-track {
		height: 4px;
		border-radius: 999px;
		background: linear-gradient(to right, #3b82f6 var(--fill), #d4d4d4 var(--fill));
	}

	.camera-slider::-webkit-slider-thumb {
		-webkit-appearance: none;
		appearance: none;
		width: 16px;
		height: 16px;
		margin-top: -6px;
		border: 2px solid #f5f5f5;
		border-radius: 999px;
		background: #3b82f6;
	}

	.camera-slider:focus-visible::-webkit-slider-thumb {
		outline: 2px solid #93c5fd;
		outline-offset: 2px;
	}

	.camera-slider::-moz-range-track {
		height: 4px;
		border: none;
		border-radius: 999px;
		background: #d4d4d4;
	}

	.camera-slider::-moz-range-progress {
		height: 4px;
		border-radius: 999px;
		background: #3b82f6;
	}

	.camera-slider::-moz-range-thumb {
		width: 16px;
		height: 16px;
		border: 2px solid #f5f5f5;
		border-radius: 999px;
		background: #3b82f6;
	}
</style>
