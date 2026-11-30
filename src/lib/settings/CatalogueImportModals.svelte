<script context="module" lang="ts">
export type CropLimitAction = "truncate" | "override";
export type CropClassPrompt = {
	ic: string;
	count: number;
	limit: number;
	dropped: number;
	recent: boolean;
	thumbs: string[];
};
</script>

<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Biome 2.4 does not treat Svelte template references as uses

export let replaceWarningOpen = false;
export let replaceCancel: HTMLButtonElement | null = null;
export let onCancelReplace: () => void;
export let onConfirmReplace: () => void;

export let cropPrompt: { token: number; classes: CropClassPrompt[] } | null =
	null;
export let cropChoices: Record<string, CropLimitAction> = {};
export let cropBusy = false;
export let choicesReady = false;
export let cropCancel: HTMLButtonElement | null = null;
export let onChooseAllCrops: (action: CropLimitAction) => void;
export let onChooseCrop: (ic: string, action: CropLimitAction) => void;
export let onCancelCropLimits: () => void;
export let onConfirmCropLimits: () => void;
</script>

{#if replaceWarningOpen}
	<div
		class="fixed inset-0 z-[70] flex items-center justify-center bg-black/70 p-4"
		on:click={onCancelReplace}
	>
		<div
			class="flex w-full max-w-lg flex-col border border-neutral-700 bg-neutral-900 p-4"
			role="dialog"
			aria-modal="true"
			aria-labelledby="replace-catalogue-title"
			on:click|stopPropagation
		>
			<h2 id="replace-catalogue-title" class="text-lg font-semibold tracking-tight">
				Fully replace catalogue
			</h2>
			<p class="mt-3 text-sm text-neutral-200">
				This will replace the entire catalogue. All admin-added crops and any parts not in this tar will be permanently removed. Continue?
			</p>
			<div class="mt-4 flex justify-end gap-2">
				<button
					type="button"
					bind:this={replaceCancel}
					class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100"
					on:click={onCancelReplace}
				>
					Cancel
				</button>
				<button
					type="button"
					class="inline-flex min-h-11 items-center border border-red-800 bg-red-950 px-4 text-sm font-semibold text-red-100"
					on:click={onConfirmReplace}
				>
					Replace
				</button>
			</div>
		</div>
	</div>
{/if}

{#if cropPrompt}
	<div
		class="fixed inset-0 z-[80] flex items-center justify-center bg-black/70 p-4"
		role="presentation"
		on:click={() => {
			if (!cropBusy) onCancelCropLimits();
		}}
	>
		<div
			class="flex max-h-[85vh] w-full max-w-2xl flex-col border border-neutral-700 bg-neutral-900 p-4"
			role="dialog"
			aria-modal="true"
			aria-labelledby="crop-limit-title"
			on:click|stopPropagation
		>
			<h2 id="crop-limit-title" class="text-lg font-semibold tracking-tight">
				Crops over the limit
			</h2>
			<p class="mt-2 text-sm text-neutral-200">
				These classes have more crops than their limit. The catalogue is already saved. Truncate removes the extra crops, keeping the most recent, or a sample when the archive has no dates. Keep all raises the limit for that class. Cancel leaves this catalogue in place.
			</p>
			<div class="mt-3 flex flex-wrap gap-2">
				<button
					type="button"
					class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-3 text-sm font-semibold text-neutral-100 disabled:border-neutral-800 disabled:text-neutral-600"
					on:click={() => onChooseAllCrops("truncate")}
					disabled={cropBusy}
				>
					Truncate all
				</button>
				<button
					type="button"
					class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-3 text-sm font-semibold text-neutral-100 disabled:border-neutral-800 disabled:text-neutral-600"
					on:click={() => onChooseAllCrops("override")}
					disabled={cropBusy}
				>
					Keep all
				</button>
			</div>
			<div class="mt-3 min-h-0 flex-1 overflow-auto">
				{#each cropPrompt.classes as row, index (row.ic)}
					<fieldset class="border-t border-neutral-800 py-3">
						<legend class="font-mono text-sm text-neutral-100">{row.ic}</legend>
						<p class="mt-1 text-sm text-neutral-300">
							{row.count} crops, limit {row.limit}. Truncating drops {row.dropped}.
						</p>
						<p class="text-sm text-neutral-400">
							{row.recent
								? `Truncate keeps the ${row.limit} most recent crops.`
								: `This class has no dates. Truncate keeps ${row.limit} crops.`}
						</p>
						<div class="mt-2 flex flex-wrap gap-1">
							{#if row.thumbs.length === 0}
								<p class="text-sm text-neutral-500">No preview</p>
							{:else}
								{#each row.thumbs as src, thumbIndex (`${row.ic}-${thumbIndex}`)}
									<img
										src={src}
										alt="{row.ic} crop {thumbIndex + 1}"
										class="h-16 w-16 border border-neutral-800 bg-neutral-950 object-contain"
									/>
								{/each}
							{/if}
						</div>
						<div class="mt-2 flex flex-wrap gap-4">
							<label class="flex items-center gap-2 text-sm text-neutral-100">
								<input
									type="radio"
									name={`crop-limit-${index}`}
									class="h-4 w-4 accent-blue-500"
									checked={cropChoices[row.ic] === "truncate"}
									on:change={() => onChooseCrop(row.ic, "truncate")}
									disabled={cropBusy}
								/>
								Truncate to {row.limit}
							</label>
							<label class="flex items-center gap-2 text-sm text-neutral-100">
								<input
									type="radio"
									name={`crop-limit-${index}`}
									class="h-4 w-4 accent-blue-500"
									checked={cropChoices[row.ic] === "override"}
									on:change={() => onChooseCrop(row.ic, "override")}
									disabled={cropBusy}
								/>
								Keep all {row.count}
							</label>
						</div>
					</fieldset>
				{/each}
			</div>
			<div class="mt-4 flex justify-end gap-2">
				<button
					type="button"
					bind:this={cropCancel}
					class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-800 disabled:text-neutral-600"
					on:click={onCancelCropLimits}
					disabled={cropBusy}
				>
					Cancel
				</button>
				<button
					type="button"
					class="inline-flex min-h-11 items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
					on:click={onConfirmCropLimits}
					disabled={cropBusy || !choicesReady}
				>
					{cropBusy ? "Saving..." : "Continue"}
				</button>
			</div>
		</div>
	</div>
{/if}
