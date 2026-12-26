<!-- apps/desktop/src/lib/WorkspaceScreen.svelte -->
<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import {
		PUBLIC_PORCH_URL,
		PUBLIC_SUPABASE_ANON_KEY,
		PUBLIC_SUPABASE_URL
	} from '$app/env/public';
	import { formatDatasetSize, ManuscriptEditor, renderManuscript, StatusBadge } from '@stoa/ui';
	import {
		isProjectLicense,
		type Project,
		type ProjectLicense,
		type ProjectRevision
	} from '@stoa/types';
	import { auth } from './auth.svelte.ts';
	import {
		formatRevisionDate,
		LANGUAGE_OPTIONS,
		labelRevisions,
		languageLabel,
		LICENSE_OPTIONS,
		licenseLabel,
		saveMessage,
		statusLabel
	} from './format.ts';
	import {
		getOwnedProject,
		listProjectRevisions,
		recordRevision,
		updateProjectPublishingMeta
	} from './revisions.ts';
	import {
		onSync,
		openExternalUrl,
		openWorkspace,
		pickDatasetFile,
		pickFolder,
		prepareWorkspace,
		publishRemoteArtifacts,
		publishRevision,
		readWorkspace,
		saveSnapshot,
		stageDataset,
		syncLfs,
		watchWorkspace,
		type SaveInput
	} from './workspace.ts';

	interface Props {
		project: Project;
		authorName: string;
		authorEmail: string;
		onback: () => void;
		onprojectupdated: (project: Project) => void;
	}

	let { project, authorName, authorEmail, onback, onprojectupdated }: Props = $props();

	let workspacePath = $state('');
	let manuscript = $state('');
	let datasets = $state<{ name: string; sizeLabel: string }[]>([]);
	let revisions = $state<ProjectRevision[]>([]);
	let selectedLicense = $state<ProjectLicense | ''>(untrack(() => project.license ?? ''));
	let selectedLanguage = $state(untrack(() => project.language_code || 'en'));
	let note = $state('Save draft');
	let milestone = $state(false);
	let notice = $state('');
	let error = $state('');
	let syncMessage = $state('Watching this workspace.');
	let pending = $state(false);

	const blocks = $derived(renderManuscript(manuscript));
	const isPublishingLocked = $derived(project.published_at != null);
	const effectiveLicense = $derived<ProjectLicense | ''>(
		isPublishingLocked ? (project.license ?? selectedLicense) : selectedLicense
	);
	const effectiveLanguage = $derived(
		isPublishingLocked ? project.language_code || selectedLanguage : selectedLanguage
	);
	const labeledRevisions = $derived([...labelRevisions(revisions)].reverse());
	const porchProjectUrl = $derived(`${PUBLIC_PORCH_URL}/p/${encodeURIComponent(project.id)}`);
	const porchWorkspaceUrl = $derived(
		`${PUBLIC_PORCH_URL}/workspace/${encodeURIComponent(project.id)}`
	);

	$effect(() => {
		const id = project.id;
		selectedLicense = project.license ?? '';
		selectedLanguage = project.language_code || 'en';
		let active = true;
		void listProjectRevisions(id)
			.then((rows) => {
				if (active) revisions = rows;
			})
			.catch((caught) => {
				console.error(caught);
			});
		return () => {
			active = false;
		};
	});

	async function loadView(path: string) {
		const view = await readWorkspace(path);
		manuscript = view.manuscript;
		datasets = view.datasets.map((dataset) => ({
			name: dataset.name,
			sizeLabel: formatDatasetSize(dataset.sizeBytes)
		}));
	}

	async function refreshRevisions() {
		try {
			revisions = await listProjectRevisions(project.id);
		} catch (caught) {
			console.error(caught);
		}
	}

	onMount(() => {
		let unlisten: (() => void) | undefined;
		let cancelled = false;
		void (async () => {
			try {
				const path = await prepareWorkspace(project.repo_slug);
				if (cancelled) return;
				workspacePath = path;
				await loadView(path);
				await watchWorkspace(path);
				unlisten = await onSync((report) => {
					syncMessage = report.stored
						? 'Datasets in this workspace are stored.'
						: 'A dataset is still being stored.';
				});
			} catch (caught) {
				console.error(caught);
				if (!cancelled) error = 'The workspace could not be opened.';
			}
		})();
		return () => {
			cancelled = true;
			unlisten?.();
		};
	});

	async function chooseFolder() {
		error = '';
		try {
			const folder = await pickFolder();
			if (!folder) return;
			const path = await openWorkspace(folder);
			workspacePath = path;
			await loadView(path);
			await watchWorkspace(path);
			syncMessage = 'Watching this workspace.';
		} catch (caught) {
			console.error(caught);
			error = 'The workspace could not be opened.';
		}
	}

	async function attach() {
		error = '';
		try {
			const source = await pickDatasetFile();
			if (!source || workspacePath.length === 0) return;
			const dataset = await stageDataset(workspacePath, source);
			datasets = [
				...datasets.filter((item) => item.name !== dataset.name),
				{ name: dataset.name, sizeLabel: formatDatasetSize(dataset.sizeBytes) }
			];
		} catch (caught) {
			console.error(caught);
			error = 'The dataset could not be attached.';
		}
	}

	async function openPorch(url: string) {
		error = '';
		try {
			await openExternalUrl(url);
		} catch (caught) {
			console.error(caught);
			error = 'The porch link could not be opened in your browser.';
		}
	}

	async function save(publish: boolean) {
		error = '';
		notice = '';
		if (publish && !isProjectLicense(effectiveLicense)) {
			error = 'Choose a license before publishing files to the porch.';
			return;
		}
		pending = true;
		const payload: SaveInput = {
			workspacePath,
			message: note,
			authorName,
			authorEmail,
			manuscript,
			isMilestone: publish && milestone
		};
		try {
			let currentProject = project;
			if (
				publish &&
				!isPublishingLocked &&
				isProjectLicense(effectiveLicense) &&
				(effectiveLicense !== currentProject.license ||
					effectiveLanguage !== currentProject.language_code)
			) {
				currentProject = await updateProjectPublishingMeta(
					currentProject.id,
					effectiveLicense,
					effectiveLanguage
				);
				onprojectupdated(currentProject);
			}

			const receipt = publish ? await publishRevision(payload) : await saveSnapshot(payload);
			await syncLfs(workspacePath);
			await recordRevision(currentProject.id, receipt);
			notice = publish ? 'Revision published.' : 'Draft saved.';

			if (publish && isProjectLicense(effectiveLicense) && auth.session?.access_token) {
				try {
					const remote = await publishRemoteArtifacts({
						workspacePath,
						apiUrl: PUBLIC_SUPABASE_URL,
						anonKey: PUBLIC_SUPABASE_ANON_KEY,
						accessToken: auth.session.access_token,
						projectId: currentProject.id,
						commitHash: receipt.commitHash,
						commitSummary: receipt.summary,
						license: effectiveLicense,
						languageCode: effectiveLanguage
					});
					const totalFiles = remote.uploadedCount + remote.dedupedCount;
					if (!remote.skippedDisabled && totalFiles > 0) {
						const noun = totalFiles === 1 ? 'file' : 'files';
						notice = `Revision published and ${totalFiles} ${noun} verified on the porch.`;
					}
					const refreshed = await getOwnedProject(currentProject.id).catch(() => null);
					if (refreshed) onprojectupdated(refreshed);
				} catch (remoteError) {
					console.error(remoteError);
					error =
						'The revision is saved on this computer, but published files could not be uploaded right now.';
				}
			}

			await Promise.all([loadView(workspacePath), refreshRevisions()]);
		} catch (caught) {
			console.error(caught);
			error = saveMessage(caught);
		} finally {
			pending = false;
		}
	}
</script>

<section data-testid="desktop-workspace">
	<div class="flex flex-wrap items-center justify-between gap-3">
		<button class="btn btn-ghost btn-sm" type="button" onclick={onback}>All projects</button>
		<div class="flex flex-wrap items-center gap-2">
			<StatusBadge status={project.status} label={statusLabel(project.status)} />
			<button
				class="btn btn-outline btn-sm"
				type="button"
				onclick={() => void openPorch(porchProjectUrl)}
			>
				Open on the porch
			</button>
			{#if project.status === 'draft'}
				<button
					class="btn btn-ghost btn-sm"
					type="button"
					onclick={() => void openPorch(porchWorkspaceUrl)}
				>
					Manage listing
				</button>
			{/if}
		</div>
	</div>

	<h1 class="font-display mt-3 text-4xl">{project.title}</h1>
	<p class="mt-2 text-sm" role="status">{syncMessage}</p>
	{#if project.status === 'draft'}
		<p class="text-base-content/75 mt-2 text-sm">
			Drafts stay private until you add a Plain English Summary and Technical Abstract and list the
			project from Manage listing.
		</p>
	{/if}

	<div class="mt-4 flex flex-wrap gap-3">
		<button class="btn btn-outline btn-sm" type="button" onclick={() => void chooseFolder()}>
			Choose a folder
		</button>
	</div>

	<div class="border-base-300 rounded-box mt-6 grid gap-4 border p-4 sm:grid-cols-2">
		{#if isPublishingLocked && project.license}
			<div class="flex flex-wrap items-center gap-2 sm:col-span-2">
				<span class="badge badge-outline">{licenseLabel(project.license)}</span>
				<span class="badge badge-ghost">{languageLabel(project.language_code)}</span>
				<span class="text-base-content/70 text-sm">
					License and primary language are locked after first publication.
				</span>
			</div>
		{:else}
			<label class="flex flex-col gap-1">
				<span class="font-semibold">Open license (required to publish files)</span>
				<select
					class="select select-bordered"
					disabled={pending}
					bind:value={selectedLicense}
					data-testid="desktop-license"
				>
					<option value="">Choose a license</option>
					{#each LICENSE_OPTIONS as option (option.value)}
						<option value={option.value}>{option.label}</option>
					{/each}
				</select>
			</label>
			<label class="flex flex-col gap-1">
				<span class="font-semibold">Primary language</span>
				<select
					class="select select-bordered"
					disabled={pending}
					bind:value={selectedLanguage}
					data-testid="desktop-language"
				>
					{#each LANGUAGE_OPTIONS as option (option.code)}
						<option value={option.code}>{option.label}</option>
					{/each}
				</select>
			</label>
		{/if}
	</div>

	<label class="mt-6 flex flex-col gap-1">
		<span class="font-semibold">Note for this revision</span>
		<input class="input-bordered input" bind:value={note} />
	</label>
	<label class="mt-3 flex items-center gap-2">
		<input class="checkbox" type="checkbox" bind:checked={milestone} />
		<span>Mark this revision as a milestone</span>
	</label>
	<div class="mt-4 flex flex-wrap gap-3">
		<button
			class="btn btn-outline"
			type="button"
			disabled={pending || workspacePath.length === 0}
			onclick={() => void save(false)}
		>
			Save draft
		</button>
		<button
			class="btn btn-primary"
			type="button"
			disabled={pending || workspacePath.length === 0}
			onclick={() => void save(true)}
		>
			Publish revision
		</button>
	</div>
	{#if notice}<p class="mt-4" role="status">{notice}</p>{/if}
	{#if error}<p class="mt-4 text-error" role="alert">{error}</p>{/if}

	<div class="mt-8">
		<ManuscriptEditor
			value={manuscript}
			{blocks}
			editorLabel="Manuscript"
			previewLabel="Preview"
			datasetLabel="Datasets"
			datasetHelp="Large files are stored with this revision. You will not be asked to run any tools."
			attachLabel="Add a dataset"
			{datasets}
			onchange={(value) => (manuscript = value)}
			onrequestattach={() => void attach()}
		/>
	</div>

	<section class="mt-10" data-testid="desktop-revisions">
		<h2 class="font-display text-2xl">Recent revisions</h2>
		{#if labeledRevisions.length === 0}
			<p class="text-base-content/75 mt-2 text-sm">No revisions recorded on the porch yet.</p>
		{:else}
			<ol class="mt-3 space-y-2">
				{#each labeledRevisions as revision (revision.id)}
					<li class="border-base-300 rounded-box flex flex-wrap items-baseline justify-between gap-2 border p-3">
						<div class="flex flex-wrap items-center gap-2">
							<span class="font-semibold">{revision.label}</span>
							{#if revision.is_milestone}
								<span class="badge badge-outline badge-sm">Milestone</span>
							{/if}
						</div>
						<span class="text-sm opacity-70">{formatRevisionDate(revision.created_at)}</span>
					</li>
				{/each}
			</ol>
		{/if}
	</section>
</section>
