// apps/desktop/src/lib/revisions.ts
import {
	PROJECT_SELECT_COLUMNS,
	type Project,
	type ProjectLicense,
	type ProjectRevision
} from '@stoa/types';
import type { RevisionReceipt } from './workspace.ts';
import { supabase } from './supabase.ts';

const REVISION_SELECT_COLUMNS =
	'id, project_id, commit_hash, parent_hash, summary, author_id, is_milestone, created_at';

function requireClient() {
	if (!supabase) throw new Error('missing-supabase');
	return supabase;
}

export async function listOwnedProjects(ownerId: string): Promise<Project[]> {
	if (!ownerId) return [];
	const client = requireClient();
	const { data, error } = await client
		.from('projects')
		.select(PROJECT_SELECT_COLUMNS)
		.eq('owner_id', ownerId)
		.order('created_at', { ascending: false });
	if (error) {
		console.error(error.message);
		throw new Error('projects');
	}
	return (data ?? []) as Project[];
}

export async function getOwnedProject(projectId: string): Promise<Project | null> {
	if (!projectId) return null;
	const client = requireClient();
	const { data, error } = await client
		.from('projects')
		.select(PROJECT_SELECT_COLUMNS)
		.eq('id', projectId)
		.maybeSingle();
	if (error) {
		console.error(error.message);
		throw new Error('projects');
	}
	return (data as Project | null) ?? null;
}

export async function listProjectRevisions(projectId: string): Promise<ProjectRevision[]> {
	if (!projectId) return [];
	const client = requireClient();
	const { data, error } = await client
		.from('commits')
		.select(REVISION_SELECT_COLUMNS)
		.eq('project_id', projectId)
		.order('created_at', { ascending: true });
	if (error) {
		console.error(error.message);
		throw new Error('revisions');
	}
	return (data ?? []) as ProjectRevision[];
}

/** Save license and primary language on an unlocked draft before publishing files. */
export async function updateProjectPublishingMeta(
	projectId: string,
	license: ProjectLicense,
	languageCode: string
): Promise<Project> {
	const client = requireClient();
	const { data, error } = await client
		.from('projects')
		.update({ license, language_code: languageCode })
		.eq('id', projectId)
		.select(PROJECT_SELECT_COLUMNS)
		.single();
	if (error || !data) {
		console.error(error?.message ?? 'publishing-meta');
		throw new Error('publishing-meta');
	}
	return data as Project;
}

/** Record the snapshot for the porch timeline. Row level security keeps this to the project lead. */
export async function recordRevision(projectId: string, receipt: RevisionReceipt): Promise<void> {
	const client = requireClient();
	const { error } = await client.from('commits').insert({
		project_id: projectId,
		commit_hash: receipt.commitHash,
		parent_hash: receipt.parentHash,
		summary: receipt.summary,
		is_milestone: receipt.isMilestone
	});
	if (error && error.code !== '23505') {
		console.error(error.message);
		throw new Error('save-record');
	}
	if (receipt.lfsObjects.length === 0) return;
	const { error: lfsError } = await client.from('lfs_objects').upsert(
		receipt.lfsObjects.map((object) => ({
			project_id: projectId,
			oid: object.oid,
			size_bytes: object.sizeBytes
		})),
		{ onConflict: 'project_id,oid', ignoreDuplicates: true }
	);
	if (lfsError) {
		console.error(lfsError.message);
		throw new Error('save-record');
	}
}
