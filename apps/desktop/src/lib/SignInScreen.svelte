<!-- apps/desktop/src/lib/SignInScreen.svelte -->
<script lang="ts">
	import { onDestroy } from 'svelte';
	import { auth, type SignInProvider } from './auth.svelte.ts';
	import { supabase } from './supabase.ts';
	import {
		cancelOAuthLoopback,
		onOAuthCallback,
		openExternalUrl,
		startOAuthLoopback
	} from './workspace.ts';

	let email = $state('');
	let password = $state('');
	let pasted = $state('');
	let notice = $state('');
	let error = $state('');
	let waiting = $state(false);
	let unlistenCallback: (() => void) | null = null;

	async function stopWaiting() {
		waiting = false;
		unlistenCallback?.();
		unlistenCallback = null;
		await cancelOAuthLoopback().catch(() => {});
	}

	async function attachCallbackListener() {
		unlistenCallback?.();
		unlistenCallback = await onOAuthCallback((payload) => {
			void finishLoopback(payload.url);
		});
	}

	async function finishLoopback(rawUrl: string) {
		error = '';
		try {
			const url = new URL(rawUrl);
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

	async function signInPassword(event: SubmitEvent) {
		event.preventDefault();
		if (!supabase || waiting) return;
		error = '';
		notice = '';
		try {
			const { error: authError } = await supabase.auth.signInWithPassword({
				email: email.trim(),
				password
			});
			if (authError) {
				error = 'Sign-in did not complete. Check your email and password and try again.';
			}
		} catch (caught) {
			console.error(caught);
			error = 'Sign-in did not complete. Try again.';
		} finally {
			password = '';
		}
	}

	async function sendLink(event: SubmitEvent) {
		event.preventDefault();
		if (waiting) return;
		error = '';
		notice = '';
		try {
			await attachCallbackListener();
			const redirectUrl = await startOAuthLoopback();
			await auth.sendEmailLink(email.trim(), redirectUrl);
			notice =
				'Check your inbox for a one-time sign-in link. Opening it on this computer signs this window in automatically, or paste the link below.';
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
		Researchers use ORCID. Donors and reviewers can use GitHub, Google, Microsoft, or an email link.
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
			data-testid="sign-in-microsoft"
			disabled={waiting}
			onclick={() => void provider('azure')}
		>
			Continue with Microsoft
		</button>
	</div>
	{#if waiting}
		<div class="mt-4 flex flex-wrap items-center gap-3">
			<p class="text-sm" role="status">{notice || 'Waiting for browser sign-in...'}</p>
			<button class="btn btn-ghost btn-sm" type="button" onclick={() => void stopWaiting()}>
				Cancel
			</button>
		</div>
	{:else if notice}
		<p class="mt-4" role="status">{notice}</p>
	{/if}
	<form class="mt-6 flex flex-wrap items-end gap-3" onsubmit={signInPassword}>
		<label class="flex flex-col gap-1">
			<span class="font-semibold">Email address</span>
			<input class="input input-bordered" type="email" required bind:value={email} />
		</label>
		<label class="flex flex-col gap-1">
			<span class="font-semibold">Password</span>
			<input class="input input-bordered" type="password" required bind:value={password} />
		</label>
		<button class="btn btn-neutral" type="submit" disabled={waiting}>Sign in with password</button>
	</form>
	<p class="mt-2 text-sm text-base-content/75">
		Email accounts require two-factor authentication with an authenticator app.
	</p>
	<form class="mt-6 flex flex-wrap items-end gap-3" onsubmit={sendLink}>
		<label class="flex flex-col gap-1">
			<span class="font-semibold">Email address</span>
			<input class="input input-bordered" type="email" required bind:value={email} />
		</label>
		<button class="btn btn-outline" type="submit" disabled={waiting}>Email me a sign-in link</button>
	</form>
	<form class="mt-4 flex flex-col gap-2" onsubmit={usePaste}>
		<label class="flex flex-col gap-1">
			<span class="font-semibold">Sign-in link (fallback)</span>
			<input class="input input-bordered" bind:value={pasted} placeholder="https://" />
		</label>
		<button class="btn btn-outline w-fit" type="submit">Use this link</button>
	</form>
	{#if error}<p class="text-error mt-4" role="alert">{error}</p>{/if}
</section>
