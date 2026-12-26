<!-- apps/desktop/src/lib/MfaScreen.svelte -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { auth } from './auth.svelte.ts';
	import { supabase } from './supabase.ts';

	type Mode = 'loading' | 'enroll' | 'verify';

	let mode = $state<Mode>('loading');
	let factorId = $state('');
	let qrCode = $state('');
	let secret = $state('');
	let code = $state('');
	let error = $state('');
	let copied = $state(false);
	let pending = $state(false);

	onMount(() => {
		void initialize();
	});

	async function initialize() {
		if (!supabase) {
			error = 'Two-factor verification could not be initialized.';
			return;
		}
		const { data: factors, error: listError } = await supabase.auth.mfa.listFactors();
		if (listError) {
			console.error(listError);
			error = 'Two-factor verification could not be initialized.';
			return;
		}

		const verifiedTotp = factors.totp.find((factor) => factor.status === 'verified');
		if (verifiedTotp) {
			factorId = verifiedTotp.id;
			mode = 'verify';
			return;
		}

		const unverified = factors.all.filter(
			(factor) => factor.factor_type === 'totp' && factor.status === 'unverified'
		);
		for (const stale of unverified) {
			await supabase.auth.mfa.unenroll({ factorId: stale.id });
		}

		const { data: enrolled, error: enrollError } = await supabase.auth.mfa.enroll({
			factorType: 'totp',
			friendlyName: 'Stoa Authenticator'
		});
		if (enrollError || !enrolled) {
			console.error(enrollError);
			error = 'Two-factor setup could not be started.';
			return;
		}

		factorId = enrolled.id;
		qrCode = enrolled.totp.qr_code;
		secret = enrolled.totp.secret;
		mode = 'enroll';
	}

	async function copySecret() {
		if (!secret || typeof navigator === 'undefined' || !navigator.clipboard) return;
		try {
			await navigator.clipboard.writeText(secret);
			copied = true;
		} catch (caught) {
			console.error(caught);
		}
	}

	async function submitCode(event: SubmitEvent) {
		event.preventDefault();
		if (!supabase || !factorId || pending) return;
		const cleaned = code.replace(/\s+/g, '');
		if (!/^\d{6}$/.test(cleaned)) {
			error = 'Enter the 6-digit code from your authenticator app.';
			return;
		}
		error = '';
		pending = true;
		try {
			const { data: challenge, error: challengeError } = await supabase.auth.mfa.challenge({
				factorId
			});
			if (challengeError || !challenge) {
				console.error(challengeError);
				error = 'That code did not match. Try again.';
				return;
			}
			const { error: verifyError } = await supabase.auth.mfa.verify({
				factorId,
				challengeId: challenge.id,
				code: cleaned
			});
			if (verifyError) {
				console.error(verifyError);
				error = 'That code did not match. Try again.';
				return;
			}
			await supabase.auth.refreshSession();
		} catch (caught) {
			console.error(caught);
			error = 'Two-factor verification did not complete. Try again.';
		} finally {
			pending = false;
		}
	}
</script>

<section class="max-w-lg" data-testid="desktop-mfa">
	{#if mode === 'loading'}
		<p role="status">Loading two-factor verification...</p>
	{:else if mode === 'enroll'}
		<h1 class="font-display text-4xl">Set up two-factor authentication</h1>
		<p class="mt-3">
			Email accounts require an authenticator app. Scan this QR code or enter the secret key below,
			then enter the 6-digit code to continue.
		</p>

		{#if qrCode}
			<div class="mt-6 flex flex-col items-start gap-4 rounded-box border border-base-300 bg-base-100 p-4">
				<img
					src={qrCode}
					alt="QR code for authenticator app setup"
					class="h-48 w-48 rounded bg-white p-2"
				/>
				<div class="w-full">
					<p class="text-sm font-semibold">Manual setup key</p>
					<div class="mt-1 flex flex-wrap items-center gap-2">
						<code class="rounded bg-base-200 px-2 py-1 font-mono text-sm break-all">{secret}</code>
						<button type="button" class="btn btn-outline btn-xs" onclick={() => void copySecret()}>
							{copied ? 'Copied' : 'Copy key'}
						</button>
					</div>
				</div>
			</div>
		{/if}

		<form class="mt-6 flex flex-col gap-3" onsubmit={submitCode}>
			<label class="flex flex-col gap-1">
				<span class="font-semibold">6-digit authenticator code</span>
				<input
					class="input input-bordered font-mono tracking-widest"
					type="text"
					inputmode="numeric"
					autocomplete="one-time-code"
					maxlength="6"
					required
					placeholder="123456"
					bind:value={code}
				/>
			</label>
			<button class="btn btn-primary w-fit" type="submit" disabled={pending}>
				Enable two-factor authentication
			</button>
		</form>
	{:else}
		<h1 class="font-display text-4xl">Verify with your authenticator app</h1>
		<p class="mt-3">Enter the 6-digit code from your authenticator app to continue.</p>

		<form class="mt-6 flex flex-col gap-3" onsubmit={submitCode}>
			<label class="flex flex-col gap-1">
				<span class="font-semibold">6-digit authenticator code</span>
				<input
					class="input input-bordered font-mono tracking-widest"
					type="text"
					inputmode="numeric"
					autocomplete="one-time-code"
					maxlength="6"
					required
					placeholder="123456"
					bind:value={code}
				/>
			</label>
			<button class="btn btn-primary w-fit" type="submit" disabled={pending}>
				Verify and continue
			</button>
		</form>
	{/if}

	{#if error}
		<p class="text-error mt-4" role="alert">{error}</p>
	{/if}

	<p class="mt-6 text-sm text-base-content/75">
		Lost your authenticator device? Contact Stoa support to verify your identity and reset your
		second factor.
	</p>
	<div class="mt-4">
		<button class="btn btn-ghost btn-sm" type="button" onclick={() => void auth.signOut()}>
			Sign out
		</button>
	</div>
</section>
