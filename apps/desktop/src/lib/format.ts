// apps/desktop/src/lib/format.ts
import { formatDatasetSize } from '@stoa/ui';
import type { ProjectLicense, ProjectRevision, ProjectStatus } from '@stoa/types';

export const sizeLabel = formatDatasetSize;

export interface LicenseOption {
	value: ProjectLicense;
	label: string;
}

export interface LanguageOption {
	code: string;
	label: string;
}

export interface LabeledRevision extends ProjectRevision {
	label: string;
}

export const LICENSE_OPTIONS: readonly LicenseOption[] = [
	{ value: 'cc-by-4.0', label: 'CC BY 4.0 (Attribution)' },
	{ value: 'cc0-1.0', label: 'CC0 1.0 (Public Domain)' }
];

export const LANGUAGE_OPTIONS: readonly LanguageOption[] = [
	{ code: 'en', label: 'English' },
	{ code: 'es', label: 'Spanish' },
	{ code: 'fr', label: 'French' },
	{ code: 'de', label: 'German' },
	{ code: 'pt', label: 'Portuguese' },
	{ code: 'it', label: 'Italian' },
	{ code: 'nl', label: 'Dutch' },
	{ code: 'sv', label: 'Swedish' },
	{ code: 'nb', label: 'Norwegian' },
	{ code: 'da', label: 'Danish' },
	{ code: 'fi', label: 'Finnish' },
	{ code: 'pl', label: 'Polish' },
	{ code: 'cs', label: 'Czech' },
	{ code: 'el', label: 'Greek' },
	{ code: 'tr', label: 'Turkish' },
	{ code: 'ru', label: 'Russian' },
	{ code: 'uk', label: 'Ukrainian' },
	{ code: 'he', label: 'Hebrew' },
	{ code: 'ar', label: 'Arabic' },
	{ code: 'fa', label: 'Persian' },
	{ code: 'hi', label: 'Hindi' },
	{ code: 'bn', label: 'Bengali' },
	{ code: 'ur', label: 'Urdu' },
	{ code: 'zh', label: 'Chinese' },
	{ code: 'ja', label: 'Japanese' },
	{ code: 'ko', label: 'Korean' },
	{ code: 'id', label: 'Indonesian' },
	{ code: 'vi', label: 'Vietnamese' },
	{ code: 'th', label: 'Thai' },
	{ code: 'sw', label: 'Swahili' }
];

const LANGUAGE_LABELS = new Map<string, string>(
	LANGUAGE_OPTIONS.map((option) => [option.code, option.label])
);

const INTERNAL_TERMS = new Set(['git', 'lfs', 'gix', 'oid', 'commit', 'pointer', 'worktree']);

/** Whole words only, so "avoid" and "committee" stay visible. */
function mentionsInternalTooling(text: string): boolean {
	return text
		.toLowerCase()
		.split(/[^a-z0-9]+/)
		.some((word) => INTERNAL_TERMS.has(word));
}

/** Show a researcher-facing sentence. Hide tooling details from the window. */
export function saveMessage(caught: unknown): string {
	if (caught instanceof Error && caught.message === 'save-record') {
		return 'The draft is saved on this computer. The porch timeline could not be updated.';
	}
	if (caught instanceof Error && caught.message === 'publishing-meta') {
		return 'The license and language selection could not be saved.';
	}
	const text = caught instanceof Error ? caught.message : '';
	if (text.length === 0) return 'The draft could not be saved.';
	if (mentionsInternalTooling(text)) return 'The draft could not be saved.';
	return text;
}

export function licenseLabel(license: ProjectLicense): string {
	return license === 'cc-by-4.0' ? 'CC BY 4.0' : 'CC0 1.0';
}

export function languageLabel(code: string | null | undefined): string {
	const normalized = (code ?? 'en').trim().toLowerCase();
	return LANGUAGE_LABELS.get(normalized) ?? normalized.toUpperCase();
}

export function statusLabel(status: ProjectStatus): string {
	switch (status) {
		case 'draft':
			return 'Draft';
		case 'active':
			return 'Active';
		case 'paused':
			return 'Paused';
		case 'open_foundation':
			return 'Open for adoption';
		case 'halted':
			return 'Halted';
		case 'completed':
			return 'Completed';
	}
}

/** Friendly chronological revision names. Stored hashes stay hidden. */
export function labelRevisions(revisions: ProjectRevision[]): LabeledRevision[] {
	const ordered = [...revisions].sort((left, right) => {
		const byTime = left.created_at.localeCompare(right.created_at);
		if (byTime !== 0) return byTime;
		return left.id.localeCompare(right.id);
	});
	return ordered.map((revision, index) => ({
		...revision,
		label: `Revision ${index + 1}: ${revision.summary}`
	}));
}

export function formatRevisionDate(iso: string): string {
	const parsed = new Date(iso);
	if (Number.isNaN(parsed.getTime())) return '';
	return new Intl.DateTimeFormat('en', { dateStyle: 'medium', timeStyle: 'short' }).format(parsed);
}
