<script context="module" lang="ts">
export type MarkerModelItem = {
	name: string;
	size: number;
	mtime: string | number | null;
	downloadUrl: string;
};
</script>

<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Biome 2.4 does not treat Svelte template references as uses

export let open = false;
export let baseUrl = "";
export let models: MarkerModelItem[] = [];
export let activeModel = "";
export let localFiles: string[] = [];
export let loading = false;
export let downloadingName = "";
export let downloadDone = 0;
export let downloadTotal: number | null = null;
export let error = "";
export let onRefresh: () => void;
export let onSelect: (item: MarkerModelItem) => void;
export let onClose: () => void;

function formatBytes(bytes: number): string {
	if (!Number.isFinite(bytes) || bytes < 0) return "—";
	if (bytes < 1024) return `${Math.round(bytes)} B`;
	if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
	if (bytes < 1024 * 1024 * 1024) {
		return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
	}
	return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

function formatMtime(value: string | number | null): string {
	if (value === null || value === undefined || value === "") return "—";
	if (typeof value === "number" && Number.isFinite(value)) {
		const ms = value > 1e12 ? value : value > 1e9 ? value * 1000 : value;
		if (ms > 0) {
			const date = new Date(ms);
			if (!Number.isNaN(date.getTime())) {
				return date.toLocaleString();
			}
		}
		return String(value);
	}
	const text = String(value).trim();
	if (!text) return "—";
	const numeric = Number(text);
	if (Number.isFinite(numeric) && text !== "") {
		return formatMtime(numeric);
	}
	const parsed = Date.parse(text);
	if (!Number.isNaN(parsed)) {
		return new Date(parsed).toLocaleString();
	}
	return text;
}

function matchCandidates(name: string): string[] {
	const raw = name.trim();
	if (!raw) return [];
	const flattened = raw
		.split(/[\\/]+/)
		.filter((part) => part.length > 0 && part !== "." && part !== "..")
		.join("-")
		.replace(/[\x00-\x1f:*?"<>|]/g, "");
	const list = [raw.toLowerCase()];
	if (flattened && !list.includes(flattened.toLowerCase())) {
		list.push(flattened.toLowerCase());
	}
	if (
		flattened &&
		!flattened.toLowerCase().endsWith(".onnx") &&
		!flattened.toLowerCase().endsWith(".pt")
	) {
		list.push(`${flattened.toLowerCase()}.onnx`);
		list.push(`${flattened.toLowerCase()}.pt`);
	}
	return list;
}

function isActive(name: string): boolean {
	if (!activeModel) return false;
	const active = activeModel.trim().toLowerCase();
	return matchCandidates(name).includes(active);
}

function isLocal(name: string): boolean {
	const candidates = matchCandidates(name);
	return localFiles.some((file) =>
		candidates.includes(file.trim().toLowerCase()),
	);
}

$: busy = loading || Boolean(downloadingName);
$: progressPercent =
	downloadTotal && downloadTotal > 0
		? Math.max(0, Math.min(100, Math.round((downloadDone / downloadTotal) * 100)))
		: 0;
</script>

{#if open}
	<div
		class="fixed inset-0 z-[75] flex items-center justify-center bg-black/70 p-4"
		role="presentation"
		on:click={() => {
			if (!downloadingName) onClose();
		}}
	>
		<div
			class="flex max-h-[85vh] w-full max-w-3xl flex-col border border-neutral-700 bg-neutral-900 p-4"
			role="dialog"
			aria-modal="true"
			aria-labelledby="marker-models-title"
			on:click|stopPropagation
		>
			<div class="flex flex-wrap items-start justify-between gap-3">
				<div class="min-w-0">
					<h2 id="marker-models-title" class="text-lg font-semibold tracking-tight text-neutral-100">
						Models from Marker
					</h2>
					{#if baseUrl}
						<p class="mt-0.5 truncate font-mono text-xs text-neutral-400">{baseUrl}</p>
					{/if}
				</div>
				<div class="flex items-center gap-2">
					<button
						type="button"
						class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-3 text-sm font-semibold text-neutral-100 disabled:border-neutral-800 disabled:text-neutral-600"
						on:click={onRefresh}
						disabled={busy}
					>
						{loading ? "Loading..." : "Refresh"}
					</button>
					<button
						type="button"
						class="inline-flex min-h-11 items-center border border-neutral-600 bg-neutral-800 px-4 text-sm font-semibold text-neutral-100 disabled:border-neutral-800 disabled:text-neutral-600"
						on:click={onClose}
						disabled={Boolean(downloadingName)}
					>
						Close
					</button>
				</div>
			</div>

			{#if error}
				<div
					class="mt-3 whitespace-pre-wrap break-all border border-red-800 bg-red-950/40 px-3 py-2 text-sm text-red-200"
					role="alert"
				>
					{error}
				</div>
			{/if}

			{#if downloadingName}
				<div class="mt-3 border border-neutral-700 bg-neutral-950 px-3 py-2">
					<div class="flex items-center justify-between gap-2 text-sm text-neutral-200">
						<span class="truncate">
							Downloading <span class="font-mono text-neutral-100">{downloadingName}</span>...
						</span>
						<span class="shrink-0 font-mono text-xs text-neutral-300">
							{#if downloadTotal && downloadTotal > 0}
								{formatBytes(downloadDone)} / {formatBytes(downloadTotal)} ({progressPercent}%)
							{:else if downloadDone > 0}
								{formatBytes(downloadDone)}
							{/if}
						</span>
					</div>
					<div
						class="mt-2 h-2 w-full bg-neutral-800"
						role="progressbar"
						aria-valuemin="0"
						aria-valuemax={downloadTotal && downloadTotal > 0 ? downloadTotal : 1}
						aria-valuenow={downloadDone}
						aria-label="Model download progress"
					>
						<div
							class="h-2 bg-blue-500 transition-[width] duration-150"
							style:width="{downloadTotal && downloadTotal > 0 ? progressPercent : 100}%"
						></div>
					</div>
				</div>
			{/if}

			<div class="mt-3 min-h-0 flex-1 overflow-auto border border-neutral-800 bg-neutral-950">
				{#if models.length === 0}
					<p class="p-4 text-sm text-neutral-400">
						{loading ? "Loading models..." : "No models found on Marker."}
					</p>
				{:else}
					<table class="w-full border-collapse text-left">
						<thead class="sticky top-0 bg-neutral-900 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
							<tr class="border-b border-neutral-800">
								<th class="px-3 py-2" scope="col">Name</th>
								<th class="px-3 py-2" scope="col">Size</th>
								<th class="px-3 py-2" scope="col">Modified</th>
								<th class="px-3 py-2 text-right" scope="col">Action</th>
							</tr>
						</thead>
						<tbody class="divide-y divide-neutral-800 text-sm">
							{#each models as item (item.downloadUrl + "::" + item.name)}
								<tr
									class="transition-colors {busy
										? 'opacity-70'
										: 'hover:bg-neutral-900'}"
								>
									<td class="px-3 py-2 font-mono text-neutral-100">
										<div class="flex flex-wrap items-center gap-2">
											<span class="break-all">{item.name}</span>
											{#if isActive(item.name)}
												<span class="border border-blue-500 bg-blue-950/60 px-1.5 py-0.5 font-sans text-[10px] font-semibold uppercase tracking-wider text-blue-200">
													Active
												</span>
											{:else if isLocal(item.name)}
												<span class="border border-neutral-700 bg-neutral-800 px-1.5 py-0.5 font-sans text-[10px] font-semibold uppercase tracking-wider text-neutral-300">
													Local
												</span>
											{/if}
										</div>
									</td>
									<td class="whitespace-nowrap px-3 py-2 font-mono text-neutral-300">
										{formatBytes(item.size)}
									</td>
									<td class="whitespace-nowrap px-3 py-2 text-neutral-300">
										{formatMtime(item.mtime)}
									</td>
									<td class="whitespace-nowrap px-3 py-2 text-right">
										<button
											type="button"
											class="inline-flex min-h-9 items-center border border-blue-500 bg-blue-600 px-3 text-xs font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
											disabled={busy}
											on:click={() => {
												if (!busy) onSelect(item);
											}}
										>
											{downloadingName === item.name ? "Downloading..." : "Download"}
										</button>
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				{/if}
			</div>
		</div>
	</div>
{/if}
