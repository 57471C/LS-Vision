<script context="module" lang="ts">
export type BomSource = "json" | "mssql" | "api";
export type AuthMode = "windows" | "sql";
export type MssqlFields = { server: string; database: string; user: string };
</script>

<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Biome 2.4 does not treat Svelte template references as uses

export let source: BomSource = "json";
export let auth: AuthMode = "windows";
export let mssql: MssqlFields = { server: "", database: "", user: "" };
export let mssqlPassword = "";
export let apiBaseUrl = "";
export let apiPath = "";
export let apiKey = "";
export let apiDescriptionPath = "";
export let resultsPath = "";
export let saving = false;
export let notice = "";

export let erpName = "";
export let erpUrl = "";
export let savingErp = false;
export let erpNotice = "";

export let onSaveSource: () => void;
export let onAuthChange: () => void;
export let onSaveErp: () => void;
</script>

<h2 id="settings-section-heading" class="text-lg font-semibold tracking-tight xl:col-span-2">
	Database
</h2>
<form
	class="flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4"
	on:submit|preventDefault={onSaveSource}
>
	<fieldset class="flex flex-col gap-3">
		<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
			BoM source
		</legend>
		<label class="flex items-center gap-3 text-base font-medium">
			<input
				class="h-4 w-4 accent-blue-500"
				type="radio"
				name="bom-source"
				value="mssql"
				bind:group={source}
			/>
			SQL
			<span class="text-sm font-normal text-neutral-400">vision/bom_queries.sql</span>
		</label>
		<label class="flex items-center gap-3 text-base font-medium">
			<input
				class="h-4 w-4 accent-blue-500"
				type="radio"
				name="bom-source"
				value="json"
				bind:group={source}
			/>
			JSON
			<span class="text-sm font-normal text-neutral-400">vision/sample-bom.json</span>
		</label>
		<label class="flex items-center gap-3 text-base font-medium">
			<input
				class="h-4 w-4 accent-blue-500"
				type="radio"
				name="bom-source"
				value="api"
				bind:group={source}
			/>
			API
		</label>
	</fieldset>

	{#if source === "mssql"}
		<div class="flex flex-col gap-3 border-t border-neutral-800 pt-4">
			<fieldset class="flex flex-col gap-2">
				<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
					Authentication
				</legend>
				<label class="flex items-center gap-3 text-base font-medium">
					<input
						class="h-4 w-4 accent-blue-500"
						type="radio"
						name="mssql-auth"
						value="windows"
						bind:group={auth}
						on:change={onAuthChange}
					/>
					Windows Authentication
				</label>
				<label class="flex items-center gap-3 text-base font-medium">
					<input
						class="h-4 w-4 accent-blue-500"
						type="radio"
						name="mssql-auth"
						value="sql"
						bind:group={auth}
						on:change={onAuthChange}
					/>
					SQL Server Authentication
				</label>
			</fieldset>
			<div class="grid grid-cols-1 gap-3 xl:grid-cols-2">
				<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
					Server
					<input
						class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
						bind:value={mssql.server}
						autocomplete="off"
					/>
				</label>
				<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
					Database
					<input
						class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
						bind:value={mssql.database}
						autocomplete="off"
					/>
				</label>
				<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
					<span>
						Username
						{#if auth === "sql"}
							<span class="font-normal normal-case tracking-normal text-red-400">Required</span>
						{/if}
					</span>
					<input
						class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100 disabled:bg-neutral-800 disabled:text-neutral-500"
						bind:value={mssql.user}
						autocomplete="off"
						disabled={auth === "windows"}
						required={auth === "sql"}
					/>
				</label>
				<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
					<span>
						Password
						{#if auth === "sql"}
							<span class="font-normal normal-case tracking-normal text-red-400">Required</span>
						{/if}
					</span>
					<input
						type="password"
						class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100 disabled:bg-neutral-800 disabled:text-neutral-500"
						bind:value={mssqlPassword}
						autocomplete="new-password"
						disabled={auth === "windows"}
						required={auth === "sql"}
					/>
				</label>
			</div>
			<p class="text-sm text-neutral-400">
				Inspect runs the queries in vision/bom_queries.sql.
			</p>
		</div>
	{:else if source === "api"}
		<div class="flex flex-col gap-3 border-t border-neutral-800 pt-4">
			<div class="grid grid-cols-1 gap-3 xl:grid-cols-2">
				<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
					Base URL
					<input
						type="url"
						class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
						bind:value={apiBaseUrl}
						autocomplete="off"
						placeholder="https://"
					/>
				</label>
				<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
					Endpoint path
					<input
						class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
						bind:value={apiPath}
						autocomplete="off"
						placeholder="/bom"
					/>
				</label>
			</div>
			<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
				API key
				<input
					type="password"
					class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
					bind:value={apiKey}
					autocomplete="new-password"
				/>
			</label>
			<p class="text-sm text-neutral-400">
				Stored with the other settings in the results database. Look up posts the job card number to this API.
			</p>
		</div>
	{/if}

	<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
		Description endpoint
		<input
			class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
			bind:value={apiDescriptionPath}
			autocomplete="off"
			placeholder="/VisionAppApi/ListInventoryDescription"
		/>
	</label>
	<p class="text-sm text-neutral-400">
		Optional. Unexpected codes are posted to this path on the API base URL, with the API key. The description is shown on the Not in BoM list. Leave blank to show the code only.
	</p>

	<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
		Results endpoint
		<input
			id="results-endpoint"
			class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
			bind:value={resultsPath}
			autocomplete="off"
			placeholder="/VisionAppApi/SubmitResult"
		/>
	</label>
	<p class="text-sm text-neutral-400">
		Optional. Each saved inspection is posted here with the API base URL and API key. Leave blank to keep the result on this PC only.
	</p>

	<div class="flex flex-wrap items-center gap-2">
		<button
			type="submit"
			class="inline-flex min-h-11 items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
			disabled={saving}
		>
			{saving ? "Saving..." : "Save"}
		</button>
	</div>
	{#if notice}
		<p class="text-sm text-neutral-200">{notice}</p>
	{/if}
</form>

<form
	class="flex flex-col gap-4 border border-neutral-700 bg-neutral-900 p-4"
	on:submit|preventDefault={onSaveErp}
>
	<fieldset class="flex flex-col gap-3">
		<legend class="text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
			ERP
		</legend>
		<div class="grid grid-cols-1 gap-3 xl:grid-cols-2">
			<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
				Button name
				<input
					class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
					bind:value={erpName}
					maxlength="40"
					autocomplete="off"
					placeholder="ERP"
				/>
			</label>
			<label class="flex flex-col gap-1 text-[11px] font-semibold uppercase tracking-widest text-neutral-400">
				URL
				<input
					type="url"
					class="border border-neutral-600 bg-neutral-950 px-3 py-2 text-base font-medium normal-case tracking-normal text-neutral-100"
					bind:value={erpUrl}
					autocomplete="off"
					placeholder="https://"
				/>
			</label>
		</div>
		<p class="text-sm text-neutral-400">
			The operator page shows a button with this name. It slides the URL over the vision view. Leave the URL empty to hide the button.
		</p>
	</fieldset>
	<button
		type="submit"
		class="inline-flex min-h-11 w-fit items-center border border-blue-500 bg-blue-600 px-4 text-sm font-semibold text-white disabled:border-neutral-700 disabled:bg-neutral-800 disabled:text-neutral-500"
		disabled={savingErp}
	>
		{savingErp ? "Saving..." : "Save"}
	</button>
	{#if erpNotice}
		<p class="text-sm text-neutral-200">{erpNotice}</p>
	{/if}
</form>
