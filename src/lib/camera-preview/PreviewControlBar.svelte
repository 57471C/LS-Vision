<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Biome 2.4 does not treat Svelte template references as uses

export let barEl: HTMLDivElement | undefined = undefined;
export let barVisible = false;
export let snapshotOpen = false;
export let status = "";
export let cameraType: "uvc" | "pylon" = "uvc";
export let exposureAbsolute = 156;
export let gain = 0;
export let savingControls = false;
export let controlNotice = "";
export let controlSaved = "";
export let fullRes = false;
export let focus = 50;
export let focusStatus = "";
export let focusNotice = "";

export let onPointerDown: () => void;
export let onFocusIn: () => void;
export let onFocusOut: (event: FocusEvent) => void;
export let onExposureInput: (event: Event) => void;
export let onExposureChange: (event: Event) => void;
export let onGainInput: (event: Event) => void;
export let onGainChange: (event: Event) => void;
export let onSaveControls: () => void;
export let onFullResChange: (next: boolean) => void;
export let onFocusInput: (event: Event) => void;
export let onAutoFocus: () => void;
</script>

<div
	bind:this={barEl}
	class="absolute inset-x-0 bottom-0 z-[4] flex flex-nowrap items-center gap-2.5 overflow-x-auto border-t border-neutral-800/80 bg-neutral-950/85 px-3 py-1.5 transition-all duration-200 {barVisible
		? 'translate-y-0 opacity-100'
		: 'pointer-events-none translate-y-full opacity-0'}"
	on:pointerdown|stopPropagation={onPointerDown}
	on:focusin={onFocusIn}
	on:focusout={onFocusOut}
>
	{#if status}
		<span
			class="min-w-0 max-w-64 shrink truncate font-mono text-xs tabular-nums text-neutral-200"
			title={status}
		>
			{status}
		</span>
	{:else}
		<span class="shrink-0 text-[11px] font-semibold uppercase tracking-widest text-neutral-500">
			Preview
		</span>
	{/if}
	<span class="h-4 w-px shrink-0 bg-neutral-700" aria-hidden="true"></span>
	<label
		class="flex shrink-0 items-center gap-1.5 text-[11px] font-semibold uppercase tracking-widest text-neutral-300"
		for="preview-exposure"
	>
		{cameraType === "pylon" ? "Exposure (µs)" : "Exposure"}
		<input
			id="preview-exposure"
			type="number"
			class="h-7 {cameraType === 'pylon' ? 'w-20' : 'w-16'} border border-neutral-600 bg-neutral-950 px-1.5 font-mono text-xs font-medium normal-case tracking-normal text-neutral-100"
			min={cameraType === "pylon" ? 1 : -13}
			max={cameraType === "pylon" ? 1000000 : 20000}
			step={cameraType === "pylon" ? 100 : 1}
			value={exposureAbsolute}
			aria-label="Exposure"
			disabled={snapshotOpen}
			on:input={onExposureInput}
			on:change={onExposureChange}
		/>
	</label>
	<label
		class="flex shrink-0 items-center gap-1.5 text-[11px] font-semibold uppercase tracking-widest text-neutral-300"
		for="preview-gain"
	>
		{cameraType === "pylon" ? "Gain (dB)" : "Gain"}
		<input
			id="preview-gain"
			type="number"
			class="h-7 w-14 border border-neutral-600 bg-neutral-950 px-1.5 font-mono text-xs font-medium normal-case tracking-normal text-neutral-100"
			min="0"
			max={cameraType === "pylon" ? 48 : 255}
			step={cameraType === "pylon" ? 0.5 : 1}
			value={gain}
			aria-label="Gain"
			disabled={snapshotOpen}
			on:input={onGainInput}
			on:change={onGainChange}
		/>
	</label>
	<button
		type="button"
		class="inline-flex h-7 shrink-0 items-center border border-neutral-500 bg-neutral-800 px-2 text-[11px] font-semibold uppercase tracking-widest text-neutral-100 hover:bg-neutral-700 disabled:opacity-50"
		disabled={snapshotOpen || savingControls}
		on:click={onSaveControls}
	>
		{savingControls ? "Saving..." : "Save"}
	</button>
	{#if cameraType === "uvc"}
		<span class="shrink-0 text-[11px] font-semibold uppercase tracking-widest text-neutral-300">Focus</span>
		<input
			type="range"
			class="focus-slider w-[150px] shrink-0"
			min="0"
			max="100"
			step="1"
			value={focus}
			style="--fill: {focus}%"
			aria-label="Focus"
			disabled={snapshotOpen}
			on:input={onFocusInput}
		/>
		<button
			type="button"
			class="inline-flex h-7 shrink-0 items-center border border-neutral-500 bg-neutral-800 px-2 text-[11px] font-semibold uppercase tracking-widest text-neutral-100 disabled:opacity-50"
			aria-label="Autofocus"
			disabled={snapshotOpen}
			on:click={onAutoFocus}
		>
			Auto
		</button>
		<span class="w-7 shrink-0 text-right font-mono text-xs tabular-nums text-neutral-100">{focus}</span>
	{/if}
	{#if controlNotice}
		<span class="min-w-0 max-w-44 shrink truncate text-xs text-amber-300" title={controlNotice}>{controlNotice}</span>
	{:else if controlSaved}
		<span class="shrink-0 text-xs text-emerald-300">{controlSaved}</span>
	{/if}
	{#if cameraType === "uvc"}
		{#if focusStatus}
			<span class="shrink-0 text-xs text-neutral-200">{focusStatus}</span>
		{/if}
		{#if focusNotice}
			<span class="min-w-0 max-w-36 shrink truncate text-xs text-amber-300" title={focusNotice}>{focusNotice}</span>
		{/if}
	{/if}
	<div
		class="ml-auto inline-flex shrink-0 border border-neutral-600 bg-neutral-900"
		role="group"
		aria-label="Preview resolution"
	>
		<button
			type="button"
			class="h-7 px-2 text-[11px] font-semibold uppercase tracking-widest disabled:opacity-50 {!fullRes
				? 'bg-blue-600 text-white'
				: 'bg-neutral-900 text-neutral-300 hover:text-white'}"
			aria-pressed={!fullRes}
			disabled={snapshotOpen}
			on:click={() => onFullResChange(false)}
		>
			Preview
		</button>
		<button
			type="button"
			class="h-7 border-l border-neutral-600 px-2 text-[11px] font-semibold uppercase tracking-widest disabled:opacity-50 {fullRes
				? 'bg-blue-600 text-white'
				: 'bg-neutral-900 text-neutral-300 hover:text-white'}"
			aria-pressed={fullRes}
			disabled={snapshotOpen}
			on:click={() => onFullResChange(true)}
		>
			Full res
		</button>
	</div>
</div>

<style>
	.focus-slider {
		-webkit-appearance: none;
		appearance: none;
		height: 18px;
		background: transparent;
		cursor: pointer;
	}

	.focus-slider::-webkit-slider-runnable-track {
		height: 4px;
		border-radius: 999px;
		background: linear-gradient(to right, #3b82f6 var(--fill), #d4d4d4 var(--fill));
	}

	.focus-slider::-webkit-slider-thumb {
		-webkit-appearance: none;
		appearance: none;
		width: 16px;
		height: 16px;
		margin-top: -6px;
		border: 2px solid #f5f5f5;
		border-radius: 999px;
		background: #3b82f6;
	}

	.focus-slider:focus-visible::-webkit-slider-thumb {
		outline: 2px solid #93c5fd;
		outline-offset: 2px;
	}

	.focus-slider::-moz-range-track {
		height: 4px;
		border: none;
		border-radius: 999px;
		background: #d4d4d4;
	}

	.focus-slider::-moz-range-progress {
		height: 4px;
		border-radius: 999px;
		background: #3b82f6;
	}

	.focus-slider::-moz-range-thumb {
		width: 16px;
		height: 16px;
		border: 2px solid #f5f5f5;
		border-radius: 999px;
		background: #3b82f6;
	}
</style>
