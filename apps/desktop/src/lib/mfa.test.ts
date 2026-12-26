// apps/desktop/src/lib/mfa.test.ts
import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { buildDesktopAuthUrl, decodeJwtPayload, MAX_TOTP_FACTORS, nextTotpFriendlyName, sessionRequiresMfa } from './mfa.ts';

function fakeJwt(payload: Record<string, unknown>): string {
	const b64 = Buffer.from(JSON.stringify(payload), 'utf8').toString('base64url');
	return 'eyJhbGciOiJIUzI1NiJ9.' + b64 + '.sig';
}

describe('desktop mfa helpers', () => {
	it('decodes valid JWT payloads and returns null on malformed tokens', () => {
		const token = fakeJwt({ aal: 'aal1' });
		assert.deepEqual(decodeJwtPayload(token), { aal: 'aal1' });
		assert.equal(decodeJwtPayload('not-a-jwt'), null);
	});

	it('requires MFA for email password and otp sessions at aal1', () => {
		const pwToken = fakeJwt({
			aal: 'aal1',
			amr: [{ method: 'password', timestamp: 1700000000 }],
			app_metadata: { provider: 'email' }
		});
		const otpToken = fakeJwt({
			aal: 'aal1',
			amr: [{ method: 'otp', timestamp: 1700000000 }],
			app_metadata: { provider: 'email' }
		});
		assert.equal(sessionRequiresMfa({ access_token: pwToken }), true);
		assert.equal(sessionRequiresMfa({ access_token: otpToken }), true);
	});

	it('allows email sessions once aal2 is reached', () => {
		const aal2Token = fakeJwt({
			aal: 'aal2',
			amr: [
				{ method: 'password', timestamp: 1700000000 },
				{ method: 'totp', timestamp: 1700000010 }
			],
			app_metadata: { provider: 'email' }
		});
		assert.equal(sessionRequiresMfa({ access_token: aal2Token }), false);
	});

	it('never requires MFA for OAuth sessions at aal1', () => {
		const orcidToken = fakeJwt({
			aal: 'aal1',
			amr: [{ method: 'oauth', timestamp: 1700000000 }],
			app_metadata: { provider: 'custom:orcid', providers: ['email', 'custom:orcid'] }
		});
		const githubToken = fakeJwt({
			aal: 'aal1',
			amr: [{ method: 'oauth', timestamp: 1700000000 }],
			app_metadata: { provider: 'github' }
		});
		assert.equal(sessionRequiresMfa({ access_token: orcidToken }), false);
		assert.equal(sessionRequiresMfa({ access_token: githubToken }), false);
	});
});

it('nextTotpFriendlyName labels primary and numbered backups', () => {
	assert.equal(nextTotpFriendlyName([]), 'Primary Authenticator');
	assert.equal(
		nextTotpFriendlyName([{ friendly_name: 'Primary Authenticator' }]),
		'Backup Authenticator'
	);
	assert.equal(
		nextTotpFriendlyName([
			{ friendly_name: 'Primary Authenticator' },
			{ friendly_name: 'Backup Authenticator' }
		]),
		'Backup Authenticator 2'
	);
	assert.equal(MAX_TOTP_FACTORS, 5);
});

it('buildDesktopAuthUrl constructs the browser-assisted desktop auth URL', () => {
	const url = buildDesktopAuthUrl(
		'https://staging.stoa.science/',
		'http://127.0.0.1:43210/auth/callback',
		'abcdef1234567890'
	);
	assert.equal(
		url,
		'https://staging.stoa.science/auth/desktop?redirect=http%3A%2F%2F127.0.0.1%3A43210%2Fauth%2Fcallback&state=abcdef1234567890'
	);
});
