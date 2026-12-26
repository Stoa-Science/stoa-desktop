// apps/desktop/src/lib/workspace.ts
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open } from '@tauri-apps/plugin-dialog';

export interface DatasetInfo {
	name: string;
	sizeBytes: number;
}

export interface WorkspaceView {
	manuscript: string;
	datasets: DatasetInfo[];
}

export interface TrackedLargeFile {
	path: string;
	oid: string;
	sizeBytes: number;
}

export interface RevisionReceipt {
	commitHash: string;
	parentHash: string | null;
	isMilestone: boolean;
	summary: string;
	lfsObjects: TrackedLargeFile[];
}

export interface SyncReport {
	stored: boolean;
}

export interface OAuthCallbackPayload {
	url: string;
	accessToken?: string;
	refreshToken?: string;
	state?: string;
}

export interface SaveInput {
	workspacePath: string;
	message: string;
	authorName: string;
	authorEmail: string;
	manuscript: string;
	isMilestone: boolean;
}

export interface RemotePublishInput {
	workspacePath: string;
	apiUrl: string;
	anonKey: string;
	accessToken: string;
	projectId: string;
	commitHash: string;
	commitSummary: string | null;
	license: string;
	languageCode: string;
}

export interface RemotePublishReport {
	uploadedCount: number;
	dedupedCount: number;
	skippedDisabled: boolean;
}

export function prepareWorkspace(slug: string): Promise<string> {
	return invoke('prepare_workspace_cmd', { slug });
}

export function openWorkspace(workspacePath: string): Promise<string> {
	return invoke('open_workspace_cmd', { workspacePath });
}

export function readWorkspace(workspacePath: string): Promise<WorkspaceView> {
	return invoke('read_workspace_cmd', { workspacePath });
}

export function stageDataset(workspacePath: string, sourcePath: string): Promise<DatasetInfo> {
	return invoke('stage_dataset_cmd', { workspacePath, sourcePath });
}

export function saveSnapshot(payload: SaveInput): Promise<RevisionReceipt> {
	return invoke('save_snapshot_cmd', { payload });
}

export function publishRevision(payload: SaveInput): Promise<RevisionReceipt> {
	return invoke('publish_revision_cmd', { payload });
}

export function syncLfs(workspacePath: string): Promise<string[]> {
	return invoke('sync_lfs_objects_cmd', { workspacePath });
}

export function publishRemoteArtifacts(payload: RemotePublishInput): Promise<RemotePublishReport> {
	return invoke('publish_remote_artifacts_cmd', { payload });
}

export function watchWorkspace(workspacePath: string): Promise<void> {
	return invoke('watch_workspace_cmd', { workspacePath });
}

export function onSync(handler: (report: SyncReport) => void): Promise<UnlistenFn> {
	return listen<SyncReport>('lfs-sync', (event) => handler(event.payload));
}

export function startOAuthLoopback(): Promise<string> {
	return invoke('start_oauth_loopback_cmd');
}

export function cancelOAuthLoopback(): Promise<void> {
	return invoke('cancel_oauth_loopback_cmd');
}

export function onOAuthCallback(
	handler: (payload: OAuthCallbackPayload) => void
): Promise<UnlistenFn> {
	return listen<OAuthCallbackPayload>('stoa-auth-callback', (event) => handler(event.payload));
}

export function openExternalUrl(url: string): Promise<void> {
	return invoke('open_external_url_cmd', { url });
}

export async function pickDatasetFile(): Promise<string | null> {
	const selected = await open({
		multiple: false,
		directory: false,
		title: 'Add a dataset'
	});
	return typeof selected === 'string' ? selected : null;
}

export async function pickFolder(): Promise<string | null> {
	const selected = await open({
		multiple: false,
		directory: true,
		title: 'Choose a workspace folder'
	});
	return typeof selected === 'string' ? selected : null;
}
