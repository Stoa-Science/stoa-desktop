// apps/desktop/src/lib/mfa.test.ts
import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import { decodeJwtPayload, sessionRequiresMfa } from './mfa.ts';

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
