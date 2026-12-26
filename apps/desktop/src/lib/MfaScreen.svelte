<!-- apps/desktop/src/lib/MfaScreen.svelte -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { auth } from './auth.svelte.ts';
	import { MAX_TOTP_FACTORS, nextTotpFriendlyName, sessionRequiresMfa } from './mfa.ts';
	import { supabase } from './supabase.ts';

	let {
		manageOnly = false,
		onenrolled,
		ondone
	}: {
		manageOnly?: boolean;
		onenrolled?: () => void;
		ondone?: () => void;
	} = $props();

	type Mode = 'loading' | 'enroll' | 'verify' | 'manage';

	interface VerifiedFactor {
		id: string;
		friendly_name?: string | null;
	}

	let mode = $state<Mode>('loading');
	let verifiedFactors = $state<VerifiedFactor[]>([]);
	let factorId = $state('');
	let enrollingLabel = $state('');
	let qrCode = $state('');
	let secret = $state('');
	let code = $state('');
	let error = $state('');
	let notice = $state('');
	let copied = $state(false);
	let pending = $state(false);

	onMount(() => {
		void initialize();
	});

	async function loadVerifiedFactors(): Promise<VerifiedFactor[] | null> {
		if (!supabase) return null;
		const { data: factors, error: listError } = await supabase.auth.mfa.listFactors();
		if (listError) {
			console.error(listError);
			error = 'Two-factor verification could not be started. Try again.';
			return null;
		}
		const verified = factors.totp
			.filter((factor) => factor.status === 'verified')
			.map((factor) => ({ id: factor.id, friendly_name: factor.friendly_name }));
		verifiedFactors = verified;
		return verified;
	}

	async function startEnrollment() {
		if (!supabase) {
			error = 'Two-factor verification is unavailable.';
			return;
		}
		error = '';
		notice = '';
		copied = false;
		code = '';
		pending = true;
		try {
			const { data: factors, error: listError } = await supabase.auth.mfa.listFactors();
			if (listError) {
				console.error(listError);
				error = 'Two-factor verification could not be started. Try again.';
				return;
			}
			const verified = factors.totp
				.filter((factor) => factor.status === 'verified')
				.map((factor) => ({ id: factor.id, friendly_name: factor.friendly_name }));
			verifiedFactors = verified;

			if (verified.length >= MAX_TOTP_FACTORS) {
				mode = 'manage';
				return;
			}

			const unverified = factors.all.filter(
				(factor) => factor.factor_type === 'totp' && factor.status === 'unverified'
			);
			for (const stale of unverified) {
				await supabase.auth.mfa.unenroll({ factorId: stale.id });
			}

			const friendlyName = nextTotpFriendlyName(verified);
			const { data: enrolled, error: enrollError } = await supabase.auth.mfa.enroll({
				factorType: 'totp',
				friendlyName
			});
			if (enrollError || !enrolled) {
				console.error(enrollError);
				error = 'Could not start authenticator setup. Try again.';
				return;
			}

			factorId = enrolled.id;
			enrollingLabel = friendlyName;
			qrCode = enrolled.totp.qr_code;
			secret = enrolled.totp.secret;
			mode = 'enroll';
		} finally {
			pending = false;
		}
	}

	async function initialize() {
		if (!supabase) {
			error = 'Two-factor verification is unavailable.';
			return;
		}
		const verified = await loadVerifiedFactors();
		if (verified === null) return;

		if (manageOnly || !sessionRequiresMfa(auth.session)) {
			mode = 'manage';
			return;
		}

		if (verified.length > 0) {
			factorId = verified[0].id;
			mode = 'verify';
			return;
		}

		await startEnrollment();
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
		const wasEnroll = mode === 'enroll';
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
			if (wasEnroll) {
				onenrolled?.();
			}
			await supabase.auth.refreshSession();
			if (wasEnroll) {
				await loadVerifiedFactors();
				code = '';
				qrCode = '';
				secret = '';
				notice = 'Authenticator app saved.';
				mode = 'manage';
			}
		} catch (caught) {
			console.error(caught);
			error = 'Two-factor verification could not be completed. Try again.';
		} finally {
			pending = false;
		}
	}
</script>

<section class="max-w-lg" data-testid="desktop-mfa">
	{#if mode === 'loading'}
		<p role="status">Loading</p>
	{:else if mode === 'enroll'}
		<h1 class="font-display text-4xl">
			{verifiedFactors.length > 0 ? 'Add a backup authenticator' : 'Set up two-factor authentication'}
		</h1>
		<p class="mt-3">
			{verifiedFactors.length > 0
				? 'Scan this QR code on a second device or password manager, then enter the 6-digit code to save your backup authenticator.'
				: 'Email accounts require an authenticator app. Scan this QR code or enter the setup key below, then enter the 6-digit code to continue.'}
		</p>
		{#if enrollingLabel}
			<p class="mt-2 text-sm font-medium opacity-80">{enrollingLabel}</p>
		{/if}
		{#if qrCode}
			<div
				class="mt-6 flex flex-col items-start gap-4 rounded-box border border-base-300 bg-base-100 p-4"
			>
				<img
					src={qrCode}
					alt="QR code for authenticator app setup"
					class="h-48 w-48 rounded bg-white p-2"
				/>
				<div class="w-full">
					<p class="text-xs font-medium opacity-75">Manual setup key</p>
					<div class="mt-1 flex flex-wrap items-center gap-2">
						<code class="rounded bg-base-200 px-2 py-1 font-mono text-xs break-all">
							{secret}
						</code>
						<button class="btn btn-outline btn-xs" type="button" onclick={copySecret}>
							{copied ? 'Copied' : 'Copy key'}
						</button>
					</div>
				</div>
			</div>
		{/if}
		<form class="mt-6 space-y-4" onsubmit={submitCode}>
			<label class="block">
				<span class="block text-sm font-medium">6-digit authenticator code</span>
				<input
					class="input input-bordered mt-1 w-full font-mono tracking-widest"
					type="text"
					inputmode="numeric"
					autocomplete="one-time-code"
					maxlength="6"
					required
					bind:value={code}
				/>
			</label>
			<div class="flex flex-wrap gap-3">
				<button class="btn btn-primary" type="submit" disabled={pending}>
					Enable two-factor authentication
				</button>
				{#if verifiedFactors.length > 0}
					<button
						class="btn btn-ghost"
						type="button"
						disabled={pending}
						onclick={() => {
							mode = 'manage';
							error = '';
						}}
					>
						Cancel
					</button>
				{/if}
			</div>
		</form>
	{:else if mode === 'verify'}
		<h1 class="font-display text-4xl">Verify with your authenticator app</h1>
		<p class="mt-3">Enter the 6-digit code from your authenticator app to open your workspace.</p>
		<form class="mt-6 space-y-4" onsubmit={submitCode}>
			{#if verifiedFactors.length > 1}
				<label class="block">
					<span class="block text-sm font-medium">Authenticator app</span>
					<select class="select select-bordered mt-1 w-full" bind:value={factorId}>
						{#each verifiedFactors as factor (factor.id)}
							<option value={factor.id}>
								{factor.friendly_name || 'Stoa Authenticator'}
							</option>
						{/each}
					</select>
				</label>
			{/if}
			<label class="block">
				<span class="block text-sm font-medium">6-digit authenticator code</span>
				<input
					class="input input-bordered mt-1 w-full font-mono tracking-widest"
					type="text"
					inputmode="numeric"
					autocomplete="one-time-code"
					maxlength="6"
					required
					bind:value={code}
				/>
			</label>
			<button class="btn btn-primary" type="submit" disabled={pending}>Verify and continue</button>
		</form>
		<p class="mt-6 text-sm opacity-75">
			Lost your authenticator device? Contact Stoa support to verify your identity and reset your
			second factor.
		</p>
	{:else}
		<h1 class="font-display text-4xl">Two-factor authenticators</h1>
		<p class="mt-3">
			Email accounts require a verified authenticator app. Keep a backup authenticator on a second
			device so losing one device does not lock you out.
		</p>
		{#if notice}
			<p class="mt-4 text-sm text-success" role="status">{notice}</p>
		{/if}
		{#if verifiedFactors.length < 2}
			<div class="mt-6 rounded-box border border-warning/40 bg-warning/10 p-4 text-sm">
				<p class="font-medium">Add a backup authenticator</p>
				<p class="mt-1 opacity-85">
					You currently have only one authenticator app enrolled. Add a backup on a second device or
					password manager now (up to 5 allowed) so you can still sign in if your primary device is
					lost.
				</p>
			</div>
		{/if}
		<div class="mt-6 rounded-box border border-base-300 bg-base-100 p-4">
			<div class="flex items-center justify-between gap-2">
				<h2 class="text-sm font-semibold">Enrolled authenticators</h2>
				<span class="badge badge-outline badge-sm">
					{verifiedFactors.length} / {MAX_TOTP_FACTORS}
				</span>
			</div>
			{#if verifiedFactors.length === 0}
				<p class="mt-3 text-sm opacity-75">No authenticator apps are enrolled yet.</p>
			{:else}
				<ul class="mt-3 divide-y">
					{#each verifiedFactors as factor (factor.id)}
						<li class="flex items-center justify-between py-2 text-sm">
							<span>{factor.friendly_name || 'Stoa Authenticator'}</span>
							<span class="badge badge-success badge-xs">TOTP</span>
						</li>
					{/each}
				</ul>
			{/if}
		</div>
		<div class="mt-6 flex flex-wrap gap-3">
			{#if verifiedFactors.length < MAX_TOTP_FACTORS}
				<button
					class="btn btn-primary"
					type="button"
					disabled={pending}
					onclick={() => void startEnrollment()}
				>
					{verifiedFactors.length === 0 ? 'Add authenticator app' : 'Add backup authenticator'}
				</button>
			{/if}
			<button class="btn btn-outline" type="button" onclick={() => ondone?.()}>
				Continue to workspace
			</button>
		</div>
		<p class="mt-6 text-sm opacity-75">
			Lost your authenticator device? Contact Stoa support to verify your identity and reset your
			second factor.
		</p>
	{/if}

	{#if error}<p class="text-error mt-4" role="alert">{error}</p>{/if}

	<div class="mt-8">
		<button class="btn btn-ghost btn-sm" type="button" onclick={() => void auth.signOut()}>
			Sign out
		</button>
	</div>
</section>
