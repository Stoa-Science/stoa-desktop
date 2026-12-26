<!-- apps/desktop/src/routes/+page.svelte -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { PUBLIC_PORCH_URL } from '$app/env/public';
	import { isTauri } from '@tauri-apps/api/core';
	import { StatusBadge } from '@stoa/ui';
	import type { Project } from '@stoa/types';
	import { auth } from '../lib/auth.svelte.ts';
	import { statusLabel } from '../lib/format.ts';
	import { listOwnedProjects } from '../lib/revisions.ts';
	import { openExternalUrl } from '../lib/workspace.ts';
	import { sessionRequiresMfa } from '../lib/mfa.ts';
	import MfaScreen from '../lib/MfaScreen.svelte';
	import SignInScreen from '../lib/SignInScreen.svelte';
	import WorkspaceScreen from '../lib/WorkspaceScreen.svelte';

	let shellKnown = $state(false);
	let inShell = $state(false);
	let projects = $state<Project[]>([]);
	let selected = $state<Project | null>(null);
	let error = $state('');
	let refreshing = $state(false);
	let showMfaManager = $state(false);
	let loadSeq = 0;

	onMount(() => {
		inShell = isTauri();
		shellKnown = true;
	});

	async function loadProjects(userId: string) {
		const seq = ++loadSeq;
		refreshing = true;
		error = '';
		try {
			const rows = await listOwnedProjects(userId);
			if (seq !== loadSeq) return;
			projects = rows;
		} catch (caught) {
			console.error(caught);
			if (seq === loadSeq) error = 'Your projects could not be loaded.';
		} finally {
			if (seq === loadSeq) refreshing = false;
		}
	}

	async function openNewDraft() {
		error = '';
		try {
			await openExternalUrl(`${PUBLIC_PORCH_URL}/projects/new`);
		} catch (caught) {
			console.error(caught);
			error = 'Could not open the porch in your browser.';
		}
	}

	const mfaRequired = $derived(sessionRequiresMfa(auth.session));

	$effect(() => {
		const session = auth.session;
		if (!session) {
			showMfaManager = false;
		}
		if (!session || sessionRequiresMfa(session)) {
			loadSeq += 1;
			projects = [];
			selected = null;
			refreshing = false;
			return;
		}
		void loadProjects(session.user.id);
	});

	function handleProjectUpdated(updated: Project) {
		selected = updated;
		projects = projects.map((item) => (item.id === updated.id ? updated : item));
	}

	const authorName = $derived(auth.profile?.full_name?.trim() || 'Researcher');
	const authorEmail = $derived(auth.session?.user.email || 'workspace@stoa.science');
</script>

{#if !shellKnown}
	<p role="status">Loading</p>
{:else if !inShell}
	<section>
		<h1 class="font-display text-4xl">Stoa workspace</h1>
		<p class="mt-3">Open this workspace in the Stoa desktop app.</p>
	</section>
{:else if !auth.configured}
	<section>
		<h1 class="font-display text-4xl">Stoa workspace</h1>
		<p class="mt-3">
			This preview needs a Supabase URL and anon key in the environment. Add them, then reload.
		</p>
	</section>
{:else if !auth.ready}
	<p role="status">Loading</p>
{:else if !auth.session}
	<SignInScreen />
{:else if mfaRequired || showMfaManager}
	<MfaScreen
		manageOnly={!mfaRequired && showMfaManager}
		onenrolled={() => (showMfaManager = true)}
		ondone={() => (showMfaManager = false)}
	/>
{:else if selected}
	<WorkspaceScreen
		project={selected}
		{authorName}
		{authorEmail}
		onback={() => (selected = null)}
		onprojectupdated={handleProjectUpdated}
	/>
{:else}
	<section data-testid="desktop-projects">
		<div class="flex flex-wrap items-center justify-between gap-3">
			<h1 class="font-display text-4xl">Your work</h1>
			<div class="flex flex-wrap items-center gap-2">
				<button
					class="btn btn-outline btn-sm"
					type="button"
					disabled={refreshing}
					onclick={() => {
						const userId = auth.session?.user.id;
						if (userId) void loadProjects(userId);
					}}
				>
					{refreshing ? 'Refreshing...' : 'Refresh'}
				</button>
				<button
					class="btn btn-outline btn-sm"
					type="button"
					onclick={() => (showMfaManager = true)}
				>
					Two-factor
				</button>
				<button class="btn btn-outline btn-sm" type="button" onclick={() => void auth.signOut()}>
					Sign out
				</button>
			</div>
		</div>
		{#if error}<p class="text-error mt-4" role="alert">{error}</p>{/if}
		{#if projects.length === 0}
			<p class="mt-6">You have no drafts yet. Start one on the porch, then refresh here.</p>
			<button class="btn btn-primary mt-4" type="button" onclick={() => void openNewDraft()}>
				Start a draft on the porch
			</button>
		{:else}
			<ul class="mt-6 space-y-3">
				{#each projects as project (project.id)}
					<li>
						<button
							class="btn btn-outline w-full justify-between"
							type="button"
							onclick={() => (selected = project)}
						>
							<span>{project.title}</span>
							<StatusBadge status={project.status} label={statusLabel(project.status)} />
						</button>
					</li>
				{/each}
			</ul>
		{/if}
	</section>
{/if}
