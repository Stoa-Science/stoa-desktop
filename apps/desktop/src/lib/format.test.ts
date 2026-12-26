// apps/desktop/src/lib/format.test.ts
import assert from 'node:assert/strict';
import test from 'node:test';
import type { ProjectRevision, ProjectStatus } from '@stoa/types';
import {
	formatRevisionDate,
	labelRevisions,
	languageLabel,
	licenseLabel,
	saveMessage,
	statusLabel
} from './format.ts';

function revision(overrides: Partial<ProjectRevision> = {}): ProjectRevision {
	return {
		id: 'rev-1',
		project_id: 'proj-1',
		commit_hash: 'deadbeef1234567890abcdef',
		parent_hash: null,
		summary: 'Initial draft',
		author_id: 'user-1',
		is_milestone: false,
		created_at: '2026-05-01T12:00:00Z',
		...overrides
	};
}

test('saveMessage returns tailored messages for known error codes', () => {
	assert.equal(
		saveMessage(new Error('save-record')),
		'The draft is saved on this computer. The porch timeline could not be updated.'
	);
	assert.equal(
		saveMessage(new Error('publishing-meta')),
		'The license and language selection could not be saved.'
	);
});

test('saveMessage falls back cleanly for empty or non-Error values', () => {
	assert.equal(saveMessage(new Error('')), 'The draft could not be saved.');
	assert.equal(saveMessage(null), 'The draft could not be saved.');
	assert.equal(saveMessage('network error'), 'The draft could not be saved.');
});

test('saveMessage hides internal VCS and LFS tooling terms', () => {
	const leaked = [
		'git push failed with status 128',
		'LFS pointer verification failed',
		'gix failed to open repository',
		'invalid OID in batch response',
		'Commit rejected by hook',
		'dirty worktree state'
	];
	for (const message of leaked) {
		assert.equal(saveMessage(new Error(message)), 'The draft could not be saved.');
	}
});

test('saveMessage keeps researcher-facing messages that only contain substrings', () => {
	assert.equal(
		saveMessage(new Error('Could not avoid duplicate entry.')),
		'Could not avoid duplicate entry.'
	);
	assert.equal(
		saveMessage(new Error('Waiting for committee review.')),
		'Waiting for committee review.'
	);
	assert.equal(saveMessage(new Error('Disk space is full.')), 'Disk space is full.');
});

test('licenseLabel formats supported open licenses', () => {
	assert.equal(licenseLabel('cc-by-4.0'), 'CC BY 4.0');
	assert.equal(licenseLabel('cc0-1.0'), 'CC0 1.0');
});

test('languageLabel normalizes known codes and uppercases unknown codes', () => {
	assert.equal(languageLabel('en'), 'English');
	assert.equal(languageLabel(' ES '), 'Spanish');
	assert.equal(languageLabel('Fr'), 'French');
	assert.equal(languageLabel(null), 'English');
	assert.equal(languageLabel(undefined), 'English');
	assert.equal(languageLabel('eu'), 'EU');
});

test('statusLabel maps every project status to researcher-facing copy', () => {
	const cases: [ProjectStatus, string][] = [
		['draft', 'Draft'],
		['active', 'Active'],
		['paused', 'Paused'],
		['open_foundation', 'Open for adoption'],
		['halted', 'Halted'],
		['completed', 'Completed']
	];
	for (const [status, expected] of cases) {
		assert.equal(statusLabel(status), expected);
	}
});

test('labelRevisions sorts chronologically without mutating input and hides commit hashes', () => {
	const input: ProjectRevision[] = [
		revision({
			id: 'rev-b',
			commit_hash: 'bbbbbbbbbbbbbbbb',
			summary: 'Second at tie',
			created_at: '2026-05-02T10:00:00Z'
		}),
		revision({
			id: 'rev-a',
			commit_hash: 'aaaaaaaaaaaaaaaa',
			summary: 'First at tie',
			created_at: '2026-05-02T10:00:00Z'
		}),
		revision({
			id: 'rev-0',
			commit_hash: '0000000000000000',
			summary: 'Earliest snapshot',
			created_at: '2026-05-01T08:00:00Z'
		})
	];
	const snapshotIds = input.map((item) => item.id);

	const labeled = labelRevisions(input);

	assert.deepEqual(
		input.map((item) => item.id),
		snapshotIds
	);
	assert.deepEqual(
		labeled.map((item) => item.label),
		['Revision 1: Earliest snapshot', 'Revision 2: First at tie', 'Revision 3: Second at tie']
	);
	for (const item of labeled) {
		assert.ok(!item.label.includes(item.commit_hash));
	}
	assert.deepEqual(labelRevisions([]), []);
});

test('formatRevisionDate returns empty string for invalid timestamps and formats valid ISO dates', () => {
	assert.equal(formatRevisionDate('not-a-date'), '');
	const formatted = formatRevisionDate('2026-05-15T14:30:00Z');
	assert.ok(formatted.length > 0);
	assert.ok(formatted.includes('2026'));
});
