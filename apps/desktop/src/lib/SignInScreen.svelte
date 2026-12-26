<!-- apps/desktop/src/lib/SignInScreen.svelte -->
<script lang="ts">
	import { onDestroy } from 'svelte';
	import { PUBLIC_PORCH_URL } from '$app/env/public';
	import { auth, type SignInProvider } from './auth.svelte.ts';
	import { buildDesktopAuthUrl } from './mfa.ts';
	import { supabase } from './supabase.ts';
	import {
		cancelOAuthLoopback,
		onOAuthCallback,
		openExternalUrl,
		startOAuthLoopback,
		type OAuthCallbackPayload
	} from './workspace.ts';

	let pasted = $state('');
	let notice = $state('');
	let error = $state('');
	let waiting = $state(false);
	let pendingDesktopState = $state('');
	let unlistenCallback: (() => void) | null = null;

	function generateStateNonce(): string {
		const bytes = new Uint8Array(16);
		crypto.getRandomValues(bytes);
		return Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
	}

	async function stopWaiting() {
		waiting = false;
		pendingDesktopState = '';
		unlistenCallback?.();
		unlistenCallback = null;
		await cancelOAuthLoopback().catch(() => {});
	}

	async function attachCallbackListener() {
		unlistenCallback?.();
		unlistenCallback = await onOAuthCallback((payload) => {
			void finishLoopback(payload);
		});
	}

	async function finishLoopback(payload: OAuthCallbackPayload) {
		error = '';
		const expectedState = pendingDesktopState;
		pendingDesktopState = '';
		try {
			if (payload.accessToken && payload.refreshToken) {
				if (!supabase || !expectedState || payload.state !== expectedState) {
					error = 'Sign-in did not complete. Try again.';
					return;
				}
				const { error: sessionError } = await supabase.auth.setSession({
					access_token: payload.accessToken,
					refresh_token: payload.refreshToken
				});
				if (sessionError) {
					error = 'Sign-in did not complete. Try again.';
					return;
				}
				notice = '';
				return;
			}
			const url = new URL(payload.url);
			await auth.completeCallback(url);
			notice = '';
		} catch (caught) {
			console.error(caught);
			error = 'Sign-in did not complete. Try again.';
		} finally {
			waiting = false;
			unlistenCallback?.();
			unlistenCallback = null;
		}
	}

	onDestroy(() => {
		void stopWaiting();
	});

	async function signInWithEmailBrowser() {
		if (!supabase || waiting) return;
		error = '';
		notice = '';
		waiting = true;
		try {
			const state = generateStateNonce();
			pendingDesktopState = state;
			await attachCallbackListener();
			const redirectUrl = await startOAuthLoopback();
			const desktopAuthUrl = buildDesktopAuthUrl(PUBLIC_PORCH_URL, redirectUrl, state);
			await openExternalUrl(desktopAuthUrl);
			notice =
				'Email sign-in opened in your browser so the security check can run. Complete sign-in there and this window will continue automatically.';
		} catch (caught) {
			console.error(caught);
			await stopWaiting();
			error = 'Sign-in did not complete. Try again.';
		}
	}

	async function usePaste(event: SubmitEvent) {
		event.preventDefault();
		error = '';
		const trimmed = pasted.trim();
		if (!trimmed) return;
		try {
			const url = new URL(trimmed);
			if (url.protocol !== 'https:' && url.protocol !== 'http:') {
				error = 'Sign-in did not complete. Try again.';
				return;
			}
			await auth.completeCallback(url);
			if (!auth.session) {
				error = 'Sign-in did not complete. Try again.';
				return;
			}
			await stopWaiting();
		} catch (caught) {
			console.error(caught);
			error = 'Sign-in did not complete. Try again.';
		}
	}

	async function provider(name: SignInProvider) {
		if (waiting) return;
		error = '';
		notice = '';
		waiting = true;
		try {
			pendingDesktopState = '';
			await attachCallbackListener();
			const redirectUrl = await startOAuthLoopback();
			const authorizeUrl = await auth.beginOAuthSignIn(name, redirectUrl);
			await openExternalUrl(authorizeUrl);
			notice =
				'Sign-in opened in your browser. Complete sign-in there and this window will continue automatically.';
		} catch (caught) {
			console.error(caught);
			await stopWaiting();
			error = 'Sign-in did not complete. Try again.';
		}
	}
</script>

<section data-testid="desktop-sign-in">
	<h1 class="font-display text-4xl">Stoa workspace</h1>
	<p class="mt-3 max-w-2xl">
		Researchers use ORCID. Donors and reviewers can use GitHub, Google, Microsoft, or email.
		Sign-in opens in your default browser and returns here automatically.
	</p>
	<div class="mt-6 flex flex-wrap gap-3">
		<button
			class="btn btn-primary"
			type="button"
			disabled={waiting}
			onclick={() => void provider('custom:orcid')}
		>
			Continue with ORCID
		</button>
		<button
			class="btn btn-outline"
			type="button"
			disabled={waiting}
			onclick={() => void provider('github')}
		>
			Continue with GitHub
		</button>
		<button
			class="btn btn-outline"
			type="button"
			disabled={waiting}
			onclick={() => void provider('google')}
		>
			Continue with Google
		</button>
		<button
			class="btn btn-outline"
			type="button"
			disabled={waiting}
			onclick={() => void provider('azure')}
		>
			Continue with Microsoft
		</button>
	</div>

	<div class="mt-8 max-w-md rounded-box border border-base-300 bg-base-100 p-4">
		<h2 class="text-sm font-semibold">Email and password</h2>
		<p class="mt-1 text-sm opacity-80">
			Email sign-in opens on the Stoa web porch so the Turnstile security check can run, then
			returns here automatically for two-factor verification.
		</p>
		<button
			class="btn btn-outline mt-4"
			type="button"
			disabled={waiting}
			data-testid="desktop-email-sign-in"
			onclick={() => void signInWithEmailBrowser()}
		>
			Sign in with email in browser
		</button>
	</div>

	{#if waiting}
		<div class="mt-4">
			<button class="btn btn-ghost btn-sm" type="button" onclick={() => void stopWaiting()}>
				Cancel waiting for browser
			</button>
		</div>
	{/if}

	<form class="mt-8 max-w-md space-y-3" onsubmit={usePaste}>
		<label class="block">
			<span class="block text-sm font-medium">Paste a sign-in callback link</span>
			<input
				class="input input-bordered mt-1 w-full"
				type="url"
				placeholder="http://127.0.0.1:..."
				bind:value={pasted}
			/>
		</label>
		<button class="btn btn-ghost btn-sm" type="submit">Finish with pasted link</button>
	</form>

	{#if notice}<p class="mt-4 text-sm text-success" role="status">{notice}</p>{/if}
	{#if error}<p class="mt-4 text-sm text-error" role="alert">{error}</p>{/if}
</section>
