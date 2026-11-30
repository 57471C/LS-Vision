<script context="module" lang="ts">
import type { DinoMatch } from "$lib/dino-feedback";
import type { MetrologySpan } from "$lib/metrology";

export type PreviewDetectionMark = {
	ic: string;
	classIc: string;
	confidence: number;
	x: number;
	y: number;
	w: number;
	h: number;
	color: string;
	index: number;
	embed: boolean;
	sensor: [number, number, number, number];
	catalogueMiss: boolean;
	dinoMatches: DinoMatch[];
	metrologyNote: string;
	metrologyMismatch: boolean;
	spans: MetrologySpan[];
};
</script>

<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Biome 2.4 does not treat Svelte template references as uses
// biome-ignore-all lint/correctness/noUnusedImports: Biome 2.4 does not treat Svelte template references as uses

import { dinoDisagrees, dinoMatchChoice } from "$lib/dino-feedback";

export let detectMarks: PreviewDetectionMark[] = [];
export let admin = false;
export let selected: number[] = [];
export let assignBusy = false;
export let saveBusy = false;
export let saveNote = "";

export let selectedMatch: (mark: PreviewDetectionMark) => DinoMatch | undefined;
export let selectedIc: (mark: PreviewDetectionMark) => string;
export let onToggleMark: (index: number) => void;
export let onChooseMatch: (index: number, event: Event) => void;
export let onAssignAs: (mark: PreviewDetectionMark, ic: string) => void;
export let onOpenCatalogueCapture: (mark: PreviewDetectionMark) => void;
export let onSaveReferences: () => void;
export let onClearDetect: () => void;
</script>

<div
	class="absolute left-3 top-3 z-[4] max-h-[75vh] w-[min(28rem,calc(100%-1.5rem))] overflow-auto border border-neutral-700 bg-neutral-950/95 px-4 py-3"
	on:pointerdown|stopPropagation
>
	<p class="text-xs font-semibold uppercase tracking-widest text-neutral-400">
		Detections
	</p>
	{#if detectMarks.length === 0}
		<p class="mt-1 text-base text-neutral-200">No detections.</p>
	{:else}
		<ul class="mt-2 space-y-3">
			{#each detectMarks as mark, markIndex (`${markIndex}:${mark.ic}:${mark.confidence}`)}
				{@const picked = selectedMatch(mark)}
				{@const typeOff = dinoDisagrees(mark.classIc, picked ? [picked] : mark.dinoMatches)}
				<li>
					{#if admin && mark.embed}
						<button
							type="button"
							class="w-full px-1 text-left text-base font-semibold"
							class:bg-neutral-800={selected.includes(mark.index)}
							class:text-blue-300={typeOff}
							class:text-neutral-100={!typeOff}
							aria-pressed={selected.includes(mark.index)}
							on:click={() => onToggleMark(mark.index)}
						>
							{mark.ic}
							<span class="text-sm font-normal text-neutral-400">{mark.confidence.toFixed(2)}</span>
						</button>
					{:else}
						<p
							class="px-1 text-base font-semibold"
							class:text-blue-300={typeOff}
							class:text-neutral-100={!typeOff}
						>
							{mark.ic}
							<span class="text-sm font-normal text-neutral-400">{mark.confidence.toFixed(2)}</span>
						</p>
					{/if}
					{#if mark.dinoMatches.length > 0}
						<div class="mt-1 flex items-center gap-2">
							<label class="min-w-0 flex-1" for={"dino-match-" + mark.index}>
								<span class="sr-only">Closest matches for {mark.classIc}</span>
								<select
									id={"dino-match-" + mark.index}
									class="w-full border border-neutral-600 bg-neutral-950 px-2 py-1.5 text-sm text-neutral-100"
									value={selectedIc(mark)}
									on:change={(event) => onChooseMatch(mark.index, event)}
								>
									{#each mark.dinoMatches as hit (hit.ic)}
										<option value={hit.ic} title={hit.ic}>{dinoMatchChoice(hit)}</option>
									{/each}
								</select>
							</label>
							{#if admin}
								<button
									type="button"
									class="shrink-0 border border-blue-500 bg-blue-600 px-3 py-1.5 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
									disabled={assignBusy || selectedIc(mark).length === 0}
									on:click={() => onAssignAs(mark, selectedIc(mark))}
								>
									Append
								</button>
							{/if}
						</div>
					{/if}
					{#if mark.catalogueMiss}
						<button
							type="button"
							class="mt-1 px-1 text-left text-xs font-semibold text-amber-200"
							on:click={() => onOpenCatalogueCapture(mark)}
						>
							Save to catalogue
						</button>
					{/if}
					{#if mark.metrologyNote}
						<p class="px-1 text-xs font-semibold text-red-200">{mark.metrologyNote}</p>
					{/if}
				</li>
			{/each}
		</ul>
	{/if}
	{#if admin && detectMarks.some((mark) => mark.embed)}
		<div class="mt-3">
			<button
				type="button"
				class="border border-neutral-600 bg-neutral-800 px-2 py-1 text-xs font-semibold text-neutral-100 disabled:border-neutral-700 disabled:text-neutral-500"
				disabled={saveBusy || selected.length === 0}
				title="Appends these crops under the model class."
				on:click={onSaveReferences}
			>
				{saveBusy ? "Saving..." : "Save as reference"}
			</button>
		</div>
		{#if saveNote}
			<p class="mt-1 text-xs text-neutral-200">{saveNote}</p>
		{:else if selected.length === 0}
			<p class="mt-1 text-xs text-neutral-400">Select one or more boxes to save a reference.</p>
		{/if}
	{:else if admin && detectMarks.length > 0}
		<p class="mt-2 text-xs text-amber-200">DINOv2 is not loaded.</p>
	{/if}
	{#if admin}
		<p class="mt-2 text-xs text-neutral-400">Drag a region to capture a missed part.</p>
	{/if}
	<button
		type="button"
		class="mt-2 border border-neutral-600 bg-neutral-800 px-2 py-1 text-xs font-semibold text-neutral-100"
		on:click={onClearDetect}
	>
		Clear
	</button>
</div>
