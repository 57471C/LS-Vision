<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Biome 2.4 does not treat Svelte template references as uses
// biome-ignore-all lint/correctness/noUnusedImports: Biome 2.4 does not treat Svelte template references as uses

import type { DinoMatch } from "$lib/dino-feedback";

export let captureMark: { ic: string } | null = null;
export let captureImage = "";
export let captureBusy = false;
export let captureIc = "";
export let captureNote = "";
export let captureSuggestions: DinoMatch[] = [];
export let captureSuggestionsBusy = false;
export let classNames: string[] = [];
export let onSaveCatalogueCrop: () => void;
export let onCloseCatalogue: () => void;

export let scaleModal = false;
export let pendingScale: {
	pixels: number;
	width: number;
	height: number;
} | null = null;
export let scaleInput: HTMLInputElement | undefined = undefined;
export let scaleMm = "";
export let scaleSaving = false;
export let scaleError = "";
export let onConfirmScale: () => void;
export let onCancelScale: () => void;

export let snapshotOpen = false;
export let snapshotFolder = "";
export let snapshotDay = "";
export let nameInput: HTMLInputElement | undefined = undefined;
export let snapshotName = "";
export let snapshotBusy = false;
export let snapshotMessage = "";
export let onConfirmSnapshot: () => void;
export let onCancelSnapshot: () => void;
</script>

{#if captureMark}
	<div
		class="absolute inset-0 z-[7] flex items-center justify-center bg-black/60 px-4"
		role="dialog"
		aria-label="Save catalogue crop"
		on:pointerdown|stopPropagation
	>
		<div class="w-80 max-w-full border border-neutral-700 bg-neutral-950 px-3 py-3">
			<p class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
				Catalogue
			</p>
			<p class="mt-1 font-mono text-sm text-neutral-100">{captureMark.ic}</p>
			{#if captureImage}
				<img
					src={captureImage}
					alt="Crop"
					class="mt-2 max-h-40 w-full border border-neutral-800 object-contain"
				/>
			{:else if captureBusy}
				<p class="mt-2 text-xs text-neutral-300">Reading the crop...</p>
			{/if}
			{#if captureSuggestions.length > 0}
				<div class="mt-2">
					<p class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
						Closest matches
					</p>
					<ul class="mt-1 space-y-1">
						{#each captureSuggestions as hit (hit.ic)}
							<li>
								<button
									type="button"
									class="w-full border px-2 py-1 text-left disabled:opacity-50 {captureIc.trim() ===
									hit.ic
										? 'border-blue-500 bg-blue-950/60'
										: 'border-neutral-700 bg-neutral-900 hover:border-neutral-500'}"
									disabled={captureBusy}
									on:click={() => {
										captureIc = hit.ic;
									}}
								>
									<span class="flex items-baseline justify-between gap-2">
										<span class="truncate font-mono text-xs font-semibold text-neutral-100">
											{hit.ic}
										</span>
										<span class="shrink-0 font-mono text-xs tabular-nums text-neutral-300">
											{hit.score.toFixed(2)}
										</span>
									</span>
									{#if hit.description}
										<span
											class="block truncate text-xs text-neutral-400"
											title={hit.description}
										>
											{hit.description}
										</span>
									{/if}
								</button>
							</li>
						{/each}
					</ul>
				</div>
			{:else if captureSuggestionsBusy}
				<p class="mt-2 text-xs text-neutral-400">Finding closest matches...</p>
			{/if}
			<label
				class="mt-2 flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400"
				for="catalogue-ic"
			>
				IC
				<input
					id="catalogue-ic"
					bind:value={captureIc}
					list="catalogue-class-names"
					class="border border-neutral-600 bg-neutral-950 px-2 py-1 font-mono text-sm font-medium normal-case tracking-normal text-neutral-100"
					disabled={captureBusy}
					autocomplete="off"
					spellcheck="false"
				/>
			</label>
			<datalist id="catalogue-class-names">
				{#each classNames as name, nameIndex (nameIndex)}
					<option value={name}></option>
				{/each}
			</datalist>
			<div class="mt-2 flex items-center gap-2">
				<button
					type="button"
					class="border border-blue-500 bg-blue-600 px-2 py-1 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
					disabled={captureBusy || captureIc.trim().length === 0 || !captureImage}
					on:click={onSaveCatalogueCrop}
				>
					{captureBusy && captureImage ? "Saving..." : "Save"}
				</button>
				<button
					type="button"
					class="border border-neutral-600 bg-neutral-800 px-2 py-1 text-sm font-semibold text-neutral-100"
					disabled={captureBusy}
					on:click={onCloseCatalogue}
				>
					Cancel
				</button>
			</div>
			{#if captureNote}
				<p class="mt-1 text-xs text-amber-200">{captureNote}</p>
			{/if}
		</div>
	</div>
{/if}

{#if scaleModal}
	<div class="absolute inset-0 z-20 flex items-center justify-center bg-black/70 p-4">
		<form
			class="w-full max-w-md border border-neutral-700 bg-neutral-900 p-4"
			role="dialog"
			aria-modal="true"
			aria-labelledby="scale-title"
			on:submit|preventDefault={onConfirmScale}
		>
			<h2 id="scale-title" class="text-base font-semibold tracking-tight">Known length</h2>
			<p class="mt-2 text-sm text-neutral-300">
				The line is {pendingScale ? Math.round(pendingScale.pixels) : 0} px. Enter its real length.
			</p>
			<label
				class="mt-3 flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400"
				for="scale-length"
			>
				Length
				<span class="flex items-center gap-2 normal-case tracking-normal">
					<input
						bind:this={scaleInput}
						bind:value={scaleMm}
						id="scale-length"
						class="min-w-0 flex-1 border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-base font-medium text-neutral-100"
						inputmode="decimal"
						autocomplete="off"
						spellcheck="false"
						disabled={scaleSaving}
					/>
					<span class="font-mono text-sm text-neutral-300">mm</span>
				</span>
			</label>
			{#if scaleError}
				<p class="mt-2 text-sm text-amber-200">{scaleError}</p>
			{/if}
			<div class="mt-4 flex flex-wrap items-center gap-2">
				<button
					type="submit"
					class="inline-flex min-h-11 items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
					disabled={scaleSaving}
				>
					{scaleSaving ? "Saving..." : "Save"}
				</button>
				<button
					type="button"
					class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100"
					on:click={onCancelScale}
					disabled={scaleSaving}
				>
					Cancel
				</button>
			</div>
		</form>
	</div>
{/if}

{#if snapshotOpen}
	<div class="absolute inset-0 z-10 flex items-center justify-center bg-black/70 p-4">
		<form
			class="w-full max-w-md border border-neutral-700 bg-neutral-900 p-4"
			role="dialog"
			aria-modal="true"
			aria-labelledby="snapshot-title"
			on:submit|preventDefault={onConfirmSnapshot}
		>
			<h2 id="snapshot-title" class="text-base font-semibold tracking-tight">Save training image</h2>
			<p class="mt-2 break-all font-mono text-xs text-neutral-400">
				{snapshotFolder}{snapshotFolder ? "\\" : ""}{snapshotDay}
			</p>
			<label class="mt-3 flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
				File name
				<span class="flex items-center gap-2 normal-case tracking-normal">
					<input
						bind:this={nameInput}
						bind:value={snapshotName}
						id="training-snapshot-name"
						class="min-w-0 flex-1 border border-neutral-600 bg-neutral-950 px-3 py-2 font-mono text-base font-medium text-neutral-100"
						disabled={snapshotBusy}
						autocomplete="off"
						spellcheck="false"
					/>
					<span class="font-mono text-sm text-neutral-300">.jpg</span>
				</span>
			</label>
			{#if snapshotMessage}
				<p class="mt-2 text-sm text-neutral-200">{snapshotMessage}</p>
			{/if}
			<div class="mt-4 flex flex-wrap items-center gap-2">
				<button
					type="submit"
					class="inline-flex min-h-11 items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
					disabled={snapshotBusy}
				>
					{snapshotBusy ? "Saving..." : "Save"}
				</button>
				<button
					type="button"
					class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100"
					on:click={onCancelSnapshot}
					disabled={snapshotBusy}
				>
					Cancel
				</button>
			</div>
		</form>
	</div>
{/if}
