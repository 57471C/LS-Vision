<script context="module" lang="ts">
import type { DinoMatch } from "$lib/dino-feedback";
import type { MetrologySpan } from "$lib/metrology";

export type AssignRowNote = {
	text: string;
	error: boolean;
};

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
export let selectedIndex: number | null = null;
export let assignBusyIndex: number | null = null;
export let assignNotes: Record<number, AssignRowNote> = {};

export let selectedMatch: (mark: PreviewDetectionMark) => DinoMatch | undefined;
export let selectedIc: (mark: PreviewDetectionMark) => string;
export let onSelectMark: (index: number, toggle?: boolean) => void;
export let onChooseMatch: (index: number, event: Event) => void;
export let onAssignAs: (mark: PreviewDetectionMark, ic: string) => void;
export let onOpenCatalogueCapture: (mark: PreviewDetectionMark) => void;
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
				{@const rowBusy = assignBusyIndex === mark.index}
				{@const rowNote = assignNotes[mark.index]}
				{@const isSelected = selectedIndex === mark.index}
				<li
					class="border px-2 py-1.5 {isSelected
						? 'border-white bg-neutral-800/80'
						: 'border-transparent'}"
					data-selected={isSelected ? "true" : "false"}
				>
					<button
						type="button"
						class="flex w-full items-center gap-2 text-left text-base font-semibold"
						class:text-blue-300={typeOff}
						class:text-neutral-100={!typeOff}
						aria-pressed={isSelected}
						on:click={() => onSelectMark(mark.index, true)}
					>
						<span
							class="h-2.5 w-2.5 shrink-0 rounded-full"
							style:background={mark.color}
							aria-hidden="true"
						></span>
						<span class="truncate">{mark.ic}</span>
						<span class="text-sm font-normal text-neutral-400">{mark.confidence.toFixed(2)}</span>
					</button>
					{#if mark.dinoMatches.length > 0}
						<div class="mt-1 flex items-center gap-2">
							<label class="min-w-0 flex-1" for={"dino-match-" + mark.index}>
								<span class="sr-only">Closest matches for {mark.classIc}</span>
								<select
									id={"dino-match-" + mark.index}
									class="w-full border border-neutral-600 bg-neutral-950 px-2 py-1.5 text-sm text-neutral-100"
									value={selectedIc(mark)}
									on:focus={() => onSelectMark(mark.index, false)}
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
									disabled={rowBusy || selectedIc(mark).length === 0}
									on:click={() => onAssignAs(mark, selectedIc(mark))}
								>
									{rowBusy ? "Saving..." : "Append"}
								</button>
							{/if}
						</div>
						{#if rowNote}
							<p
								class="mt-1 px-1 text-xs font-medium"
								class:text-emerald-300={!rowNote.error}
								class:text-red-300={rowNote.error}
							>
								{rowNote.text}
							</p>
						{/if}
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
