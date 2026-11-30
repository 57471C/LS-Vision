import type { CatalogMatch } from "$lib/catalog-match";

export type LiveRawBox = {
	ic: string;
	confidence: number;
	bbox: [number, number, number, number];
	slot?: number;
};

export type LiveDinoState = "idle" | "pending" | "done";

export type LiveDemoBox = {
	id: number;
	ic: string;
	confidence: number;
	bbox: [number, number, number, number];
	slot?: number;
	still: boolean;
	dinoState: LiveDinoState;
	dinoMatch: CatalogMatch | null;
};

export type DinoRequest = {
	id: number;
	stillSince: number;
	bbox: [number, number, number, number];
};

type Track = {
	id: number;
	ic: string;
	confidence: number;
	bbox: [number, number, number, number];
	anchorBbox: [number, number, number, number];
	slot?: number;
	stillSince: number;
	lastSeen: number;
	dinoState: LiveDinoState;
	dinoMatch: CatalogMatch | null;
};

export const STILL_THRESHOLD_MS = 1000;
const MATCH_MIN_IOU = 0.35;
const MATCH_FALLBACK_IOU = 0.2;
const MATCH_FALLBACK_DIST = 0.06;
const MOVE_CENTER_LIMIT = 0.025;
const MOVE_SIZE_LIMIT = 0.03;
const MOVE_ANCHOR_MIN_IOU = 0.78;
const TRACK_GRACE_MS = 400;
const MAX_DINO_PER_TICK = 2;

function clampBox(
	bbox: [number, number, number, number],
): [number, number, number, number] {
	const x1 = Math.max(0, Math.min(1, bbox[0]));
	const y1 = Math.max(0, Math.min(1, bbox[1]));
	const x2 = Math.max(x1, Math.min(1, bbox[2]));
	const y2 = Math.max(y1, Math.min(1, bbox[3]));
	return [x1, y1, x2, y2];
}

function boxArea(bbox: readonly [number, number, number, number]): number {
	return Math.max(0, bbox[2] - bbox[0]) * Math.max(0, bbox[3] - bbox[1]);
}

function boxIou(
	a: readonly [number, number, number, number],
	b: readonly [number, number, number, number],
): number {
	const ix1 = Math.max(a[0], b[0]);
	const iy1 = Math.max(a[1], b[1]);
	const ix2 = Math.min(a[2], b[2]);
	const iy2 = Math.min(a[3], b[3]);
	const inter = Math.max(0, ix2 - ix1) * Math.max(0, iy2 - iy1);
	if (inter <= 0) return 0;
	const union = boxArea(a) + boxArea(b) - inter;
	return union > 0 ? inter / union : 0;
}

function centerDistance(
	a: readonly [number, number, number, number],
	b: readonly [number, number, number, number],
): number {
	const ax = (a[0] + a[2]) / 2;
	const ay = (a[1] + a[3]) / 2;
	const bx = (b[0] + b[2]) / 2;
	const by = (b[1] + b[3]) / 2;
	return Math.hypot(ax - bx, ay - by);
}

function movedSignificantly(
	anchor: readonly [number, number, number, number],
	next: readonly [number, number, number, number],
): boolean {
	if (centerDistance(anchor, next) > MOVE_CENTER_LIMIT) return true;
	const dw = Math.abs(next[2] - next[0] - (anchor[2] - anchor[0]));
	const dh = Math.abs(next[3] - next[1] - (anchor[3] - anchor[1]));
	if (dw > MOVE_SIZE_LIMIT || dh > MOVE_SIZE_LIMIT) return true;
	return boxIou(anchor, next) < MOVE_ANCHOR_MIN_IOU;
}

export function createLiveTracker() {
	let nextId = 1;
	let tracks: Track[] = [];
	let currentNow = 0;

	function toPublic(track: Track, now: number): LiveDemoBox {
		return {
			id: track.id,
			ic: track.ic,
			confidence: track.confidence,
			bbox: track.bbox,
			...(track.slot !== undefined ? { slot: track.slot } : {}),
			still: now - track.stillSince >= STILL_THRESHOLD_MS,
			dinoState: track.dinoState,
			dinoMatch: track.dinoMatch,
		};
	}

	function visibleBoxes(now = currentNow): LiveDemoBox[] {
		return tracks
			.filter((track) => track.lastSeen === currentNow)
			.map((track) => toPublic(track, now));
	}

	function reset(): void {
		tracks = [];
		currentNow = 0;
	}

	function update(boxes: LiveRawBox[], now: number): LiveDemoBox[] {
		currentNow = now;
		const normalized = boxes
			.map((item) => ({
				ic: item.ic,
				confidence: item.confidence,
				bbox: clampBox(item.bbox),
				slot: item.slot,
			}))
			.filter((item) => boxArea(item.bbox) > 0);

		const pairs: {
			boxIndex: number;
			trackIndex: number;
			iou: number;
			dist: number;
		}[] = [];

		for (let bi = 0; bi < normalized.length; bi += 1) {
			const box = normalized[bi];
			for (let ti = 0; ti < tracks.length; ti += 1) {
				const track = tracks[ti];
				if ((box.slot ?? 0) !== (track.slot ?? 0)) continue;
				const iou = boxIou(box.bbox, track.bbox);
				const dist = centerDistance(box.bbox, track.bbox);
				if (
					iou >= MATCH_MIN_IOU ||
					(iou >= MATCH_FALLBACK_IOU && dist <= MATCH_FALLBACK_DIST)
				) {
					pairs.push({ boxIndex: bi, trackIndex: ti, iou, dist });
				}
			}
		}

		pairs.sort((a, b) => b.iou - a.iou || a.dist - b.dist);

		const matchedBoxes = new Set<number>();
		const matchedTracks = new Set<number>();

		for (const pair of pairs) {
			if (matchedBoxes.has(pair.boxIndex) || matchedTracks.has(pair.trackIndex))
				continue;
			matchedBoxes.add(pair.boxIndex);
			matchedTracks.add(pair.trackIndex);

			const box = normalized[pair.boxIndex];
			const track = tracks[pair.trackIndex];
			if (movedSignificantly(track.anchorBbox, box.bbox)) {
				track.anchorBbox = box.bbox;
				track.stillSince = now;
				track.dinoState = "idle";
				track.dinoMatch = null;
			}
			track.ic = box.ic;
			track.confidence = box.confidence;
			track.bbox = box.bbox;
			track.slot = box.slot;
			track.lastSeen = now;
		}

		for (let bi = 0; bi < normalized.length; bi += 1) {
			if (matchedBoxes.has(bi)) continue;
			const box = normalized[bi];
			tracks.push({
				id: nextId++,
				ic: box.ic,
				confidence: box.confidence,
				bbox: box.bbox,
				anchorBbox: box.bbox,
				slot: box.slot,
				stillSince: now,
				lastSeen: now,
				dinoState: "idle",
				dinoMatch: null,
			});
		}

		tracks = tracks.filter((track) => now - track.lastSeen <= TRACK_GRACE_MS);
		return visibleBoxes(now);
	}

	function takeDinoRequests(
		now: number,
		max = MAX_DINO_PER_TICK,
	): DinoRequest[] {
		const eligible = tracks
			.filter(
				(track) =>
					track.lastSeen === currentNow &&
					track.dinoState === "idle" &&
					now - track.stillSince >= STILL_THRESHOLD_MS,
			)
			.sort((a, b) => a.stillSince - b.stillSince)
			.slice(0, max);

		const requests: DinoRequest[] = [];
		for (const track of eligible) {
			track.dinoState = "pending";
			requests.push({
				id: track.id,
				stillSince: track.stillSince,
				bbox: track.bbox,
			});
		}
		return requests;
	}

	function applyDinoResult(
		id: number,
		stillSince: number,
		match: CatalogMatch | null,
	): LiveDemoBox[] {
		const track = tracks.find((item) => item.id === id);
		if (track && track.stillSince === stillSince) {
			track.dinoState = "done";
			track.dinoMatch = match;
		}
		return visibleBoxes(currentNow);
	}

	return {
		reset,
		update,
		takeDinoRequests,
		applyDinoResult,
		visibleBoxes,
	};
}
