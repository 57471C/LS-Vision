import { getContext, setContext } from "svelte";
import { derived, type Readable, type Writable } from "svelte/store";
import {
	type BarcodeRoi,
	emptyBarcodeRois,
	visibleBarcodeSlots,
} from "$lib/barcode-rois";
import type { CatalogMatch, TwoPassMatch } from "$lib/catalog-match";
import { type DetectRoi, emptyDetectRois } from "$lib/detect-rois";
import type { MetrologyResult } from "$lib/metrology";
import type { ConsoleLine } from "$lib/operator/console";
import type { LiveDemoBox } from "$lib/operator/live-tracker";
import type { Residual } from "$lib/operator/residual";

export type { BarcodeRoi, DetectRoi, LiveDemoBox };

export type Part = { ic: string; des: string; qty: number };

export type InspectView = {
	status: string;
	message?: string;
	kitCode?: string;
	jobCard?: string;
	des?: string;
	parts?: Part[];
	kitsFound?: number;
	expectedKitCount?: number;
	info?: string;
	image?: string;
};

export type SnapshotView = {
	kitCode: string;
	image: string;
	source: string;
	takenAt: string;
	detected?: boolean;
};

export type BarcodeOverlay = {
	slot: number;
	roi: BarcodeRoi;
	trigger: boolean;
};

export type Detection = {
	// Part IC from the YOLO class name. Kit codes come from the barcode lookup.
	ic: string;
	confidence: number;
	bbox: number[];
	// Set when a matching part rule used this box as its child.
	consumed?: boolean;
	// False when saved references for this class scored at or below the threshold.
	// Absent when that class has no reference, so the box still counts.
	referenceMatch?: boolean;
	// Older catalogue label. The seen count uses `twoPass` when that field is set.
	catalogMatch?: CatalogMatch;
	// Two-pass catalogue result. QTY SEEN counts only `matched_bom`.
	twoPass?: TwoPassMatch;
	// Length and diameter check. Absent when metrology is off.
	metrology?: MetrologyResult;
	// Display category. QTY SEEN and PASS/FAIL do not read it.
	residual?: Residual;
};

export type SlotDetections = {
	slot: number;
	detections: Detection[];
	view?: InspectView;
	bom?: BomView | null;
};

export type BomView = {
	kitCode: string;
	des?: string;
	parts: Part[];
};

export type DraftMark = {
	left: number;
	top: number;
	width: number;
	height: number;
};

export type DetectState = "idle" | "running" | "done";
export type BomSource = "json" | "mssql" | "api";

const DEFAULT_SCAN_SECONDS = 8;

export type OperatorState = {
	barcode: string;
	bomSource: BomSource;
	result: InspectView | null;
	bom: BomView | null;
	loading: boolean;
	cameraIndex: number;
	cameraIndexes: number[];
	camerasReady: boolean;
	cameraLookupFailed: boolean;
	feedOn: boolean;
	feedBusy: boolean;
	snapshot: SnapshotView | null;
	detections: Detection[];
	detectMessage: string;
	detectState: DetectState;
	testMode: boolean;
	admin: boolean;
	detectRoi: DetectRoi | null;
	detectRois: (DetectRoi | null)[];
	fullFrameMode: boolean;
	detectSlot: number;
	slotResults: SlotDetections[];
	barcodeRoi: BarcodeRoi | null;
	barcodeRois: (BarcodeRoi | null)[];
	mixedKits: boolean;
	draftMark: DraftMark | null;
	drawing: boolean;
	barcodeDrawing: boolean;
	savingRoi: boolean;
	savingBarcodeRoi: boolean;
	roiMessage: string;
	paneWidth: number;
	paneHeight: number;
	frameWidth: number;
	frameHeight: number;
	barcodeScanDisabled: boolean;
	streamLeft: number;
	liveMessage: string;
	livePainted: boolean;
	liveDemo: boolean;
	liveDemoBoxes: LiveDemoBox[];
	liveDemoMessage: string;
	erpName: string;
	erpUrl: string;
	erpOpen: boolean;
	iframeFailed: boolean;
	erpChecking: boolean;
	erpLoadedUrl: string;
	modelName: string;
	barcodeDecoder: string;
	modelFiles: string[];
	modelMenuOpen: boolean;
	savingModel: boolean;
	modelNotice: string;
	partRuleWarning: boolean;
	partDescriptions: Record<string, string>;
	consoleOpen: boolean;
	consoleLines: ConsoleLine[];
};

export function initialOperator(): OperatorState {
	return {
		barcode: "",
		bomSource: "json",
		result: null,
		bom: null,
		loading: false,
		cameraIndex: 0,
		cameraIndexes: [],
		camerasReady: false,
		cameraLookupFailed: false,
		feedOn: true,
		feedBusy: false,
		snapshot: null,
		detections: [],
		detectMessage: "",
		detectState: "idle",
		testMode: false,
		admin: false,
		detectRoi: null,
		detectRois: emptyDetectRois(),
		fullFrameMode: false,
		detectSlot: 0,
		slotResults: [],
		barcodeRoi: null,
		barcodeRois: emptyBarcodeRois(),
		mixedKits: false,
		draftMark: null,
		drawing: false,
		barcodeDrawing: false,
		savingRoi: false,
		savingBarcodeRoi: false,
		roiMessage: "",
		paneWidth: 0,
		paneHeight: 0,
		frameWidth: 0,
		frameHeight: 0,
		barcodeScanDisabled: false,
		streamLeft: DEFAULT_SCAN_SECONDS,
		liveMessage: "",
		livePainted: false,
		liveDemo: false,
		liveDemoBoxes: [],
		liveDemoMessage: "",
		erpName: "",
		erpUrl: "",
		erpOpen: false,
		iframeFailed: false,
		erpChecking: false,
		erpLoadedUrl: "",
		modelName: "best.onnx",
		barcodeDecoder: "",
		modelFiles: [],
		modelMenuOpen: false,
		savingModel: false,
		modelNotice: "",
		partRuleWarning: false,
		partDescriptions: {},
		consoleOpen: false,
		consoleLines: [],
	};
}

// Values from 0 to 1 are a portion of the frame. Anything larger is pixels.
export function pixelBarcodeRoi(
	roi: BarcodeRoi | null,
	imageWidth: number,
	imageHeight: number,
): BarcodeRoi | null {
	if (!roi || imageWidth < 1 || imageHeight < 1) return null;
	const { x, y, width, height } = roi;
	const portion =
		x >= 0 && y >= 0 && x <= 1 && y <= 1 && width <= 1 && height <= 1;
	const left = portion ? x * imageWidth : x;
	const top = portion ? y * imageHeight : y;
	const boxW = portion ? width * imageWidth : width;
	const boxH = portion ? height * imageHeight : height;
	if (boxW <= 0 || boxH <= 0) return null;
	const x0 = Math.max(0, Math.min(imageWidth - 1, Math.floor(left)));
	const y0 = Math.max(0, Math.min(imageHeight - 1, Math.floor(top)));
	const x1 = Math.max(x0 + 1, Math.min(imageWidth, Math.ceil(left + boxW)));
	const y1 = Math.max(y0 + 1, Math.min(imageHeight, Math.ceil(top + boxH)));
	const croppedW = x1 - x0;
	const croppedH = y1 - y0;
	if (croppedW <= 0 || croppedH <= 0) return null;
	return { x: x0, y: y0, width: croppedW, height: croppedH };
}

export type OperatorRefs = {
	paneImage: HTMLImageElement | null;
	paneFrame: HTMLElement | null;
	liveCanvas: HTMLCanvasElement | undefined;
	imagePicker: HTMLInputElement | null;
	erpCloseButton: HTMLButtonElement | null;
	barcodeInput: HTMLInputElement | null;
};

// Handlers the page and the three panels call. The session module fills them in.
export type OperatorSession = {
	refs: OperatorRefs;
	start: () => void;
	stop: () => void;
	runInspect: () => Promise<void>;
	saveCameraIndex: (next: number) => Promise<void>;
	decodeAndInspect: () => Promise<void>;
	toggleFeed: () => void;
	toggleLiveDemo: () => void;
	beginSetRoi: () => void;
	clearDetectRoi: () => void;
	setDetectSlot: (slot: number) => void;
	toggleDetectSlot: (slot: number) => void;
	beginSetBarcodeRoi: () => void;
	clearBarcodeRoi: () => void;
	openErp: () => Promise<void>;
	rememberPaneSize: (image?: HTMLImageElement | null) => void;
	resumeLiveFeed: () => void;
	onRoiPointerDown: (event: PointerEvent) => void;
	onRoiPointerMove: (event: PointerEvent) => void;
	onRoiPointerUp: (event: PointerEvent) => void;
	chooseAndDetect: () => Promise<void>;
	chooseAndSaveReferences: () => Promise<void>;
	onImagePicked: (event: Event) => void;
	onImageCancel: () => void;
	toggleModelMenu: () => Promise<void>;
	closeModelMenu: () => void;
	chooseModel: (filename: string) => Promise<void>;
	closeErp: () => void;
	onErpKey: (event: KeyboardEvent) => void;
	onIframeError: () => void;
	openErpInBrowser: () => Promise<void>;
	toggleConsole: () => void;
	clearConsole: () => void;
	dismissPartRuleWarning: () => void;
};

export type OperatorStores = {
	operator: Writable<OperatorState>;
	camerasMissing: Readable<boolean>;
	cameraFeedOn: Readable<boolean>;
	barcodeOverlays: Readable<BarcodeOverlay[]>;
} & OperatorSession;

const OPERATOR = Symbol("ls-vision-operator");

export function createOperatorViews(operator: Writable<OperatorState>) {
	// The live view reads these stores so the pane updates when the camera list arrives.
	const camerasMissing = derived(
		operator,
		(state) => state.camerasReady && state.cameraIndexes.length === 0,
	);
	const cameraFeedOn = derived(
		operator,
		(state) =>
			(state.camerasReady &&
				state.cameraIndexes.includes(Number(state.cameraIndex))) ||
			(state.cameraLookupFailed && !state.camerasReady),
	);
	const barcodeOverlays = derived(operator, (state) => {
		if (state.barcodeScanDisabled) return [];
		const overlays: BarcodeOverlay[] = [];
		for (const entry of visibleBarcodeSlots(
			state.barcodeRois,
			state.detectRois,
			{ admin: state.admin, fullFrameMode: state.fullFrameMode },
		)) {
			const box = pixelBarcodeRoi(entry.roi, state.paneWidth, state.paneHeight);
			if (box)
				overlays.push({ slot: entry.slot, roi: box, trigger: entry.trigger });
		}
		return overlays;
	});
	return { camerasMissing, cameraFeedOn, barcodeOverlays };
}

export function provideOperator(stores: OperatorStores): void {
	setContext(OPERATOR, stores);
}

export function useOperator(): OperatorStores {
	const stores = getContext<OperatorStores | undefined>(OPERATOR);
	if (!stores) throw new Error("Operator store is missing");
	return stores;
}
