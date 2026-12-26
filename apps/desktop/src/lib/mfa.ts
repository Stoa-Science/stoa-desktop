// apps/desktop/src/lib/mfa.ts

/**
 * Client-side helpers for the email account MFA gate on desktop.
 *
 * Email-authenticated sessions (password, OTP, magic link, recovery) must reach
 * aal2 before accessing the workspace. OAuth sessions (ORCID, GitHub, Google,
 * Microsoft) are not gated here.
 */

export interface JwtPayload {
	amr?: unknown;
	aal?: unknown;
	app_metadata?: unknown;
}

export interface MfaSessionLike {
	access_token?: string | null;
}

const EMAIL_AMR_METHODS = new Set(['password', 'otp', 'magiclink', 'recovery']);
const NON_EMAIL_AMR_METHODS = new Set(['oauth', 'sso/saml', 'saml', 'sso', 'passkey', 'webauthn']);

export function decodeJwtPayload(token: string): JwtPayload | null {
	const parts = token.split('.');
	if (parts.length !== 3) return null;
	try {
		const normalized = parts[1].replace(/-/g, '+').replace(/_/g, '/');
		const padded = normalized.padEnd(Math.ceil(normalized.length / 4) * 4, '=');
		const decoded = atob(padded);
		const payload: unknown = JSON.parse(decoded);
		if (payload !== null && typeof payload === 'object' && !Array.isArray(payload)) {
			return payload as JwtPayload;
		}
		return null;
	} catch {
		return null;
	}
}

export function sessionRequiresMfa(session: MfaSessionLike | null | undefined): boolean {
	const token = session?.access_token;
	if (typeof token !== 'string' || token.length === 0) return false;

	const payload = decodeJwtPayload(token);
	if (payload === null) return false;
	if (payload.aal === 'aal2') return false;

	const amr = Array.isArray(payload.amr)
		? payload.amr
				.map((entry) => {
					if (typeof entry === 'string') return entry;
					if (entry !== null && typeof entry === 'object' && 'method' in entry) {
						const method = (entry as { method?: unknown }).method;
						return typeof method === 'string' ? method : null;
					}
					return null;
				})
				.filter((method): method is string => method !== null)
		: [];

	if (amr.some((method) => EMAIL_AMR_METHODS.has(method))) return true;
	if (amr.some((method) => NON_EMAIL_AMR_METHODS.has(method))) return false;

	const metadata =
		payload.app_metadata !== null &&
		typeof payload.app_metadata === 'object' &&
		!Array.isArray(payload.app_metadata)
			? (payload.app_metadata as { provider?: unknown })
			: null;

	return metadata?.provider === 'email';
}

/** Maximum number of TOTP authenticator factors allowed per account. */
export const MAX_TOTP_FACTORS = 5;

export interface TotpFactorLike {
	friendly_name?: string | null;
}

export function nextTotpFriendlyName(existing: ReadonlyArray<TotpFactorLike>): string {
	if (existing.length === 0) return 'Primary Authenticator';
	const taken = new Set(
		existing
			.map((factor) => (factor.friendly_name ?? '').trim().toLowerCase())
			.filter((name) => name.length > 0)
	);
	if (!taken.has('backup authenticator')) return 'Backup Authenticator';
	for (let index = 2; index <= MAX_TOTP_FACTORS + 5; index += 1) {
		const candidate = `Backup Authenticator ${index}`;
		if (!taken.has(candidate.toLowerCase())) return candidate;
	}
	return 'Backup Authenticator';
}

export function buildDesktopAuthUrl(porchUrl: string, redirectUrl: string, state: string): string {
	const base = porchUrl.replace(/\/+$/, '');
	const params = new URLSearchParams({ redirect: redirectUrl, state });
	return `${base}/auth/desktop?${params.toString()}`;
}
