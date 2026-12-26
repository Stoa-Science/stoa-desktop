<!-- apps/desktop/src/routes/auth/callback/+page.svelte -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { auth } from '../../../lib/auth.svelte.ts';

	let error = $state('');

	onMount(() => {
		void finish();
	});

	async function finish() {
		try {
			await auth.completeCallback(page.url);
			await goto(resolve('/'));
		} catch (caught) {
			console.error(caught);
			error = 'Sign-in did not complete. Try again.';
		}
	}
</script>

<section data-testid="auth-callback">
	{#if error}
		<p class="text-error" role="alert">{error}</p>
		<a class="btn mt-4 btn-primary" href={resolve('/')}>Back to the workspace</a>
	{:else}
		<p role="status">Loading</p>
	{/if}
</section>
