<!-- apps/desktop/src/routes/+layout.svelte -->
<script lang="ts">
	import { onMount } from 'svelte';
	import { auth } from '../lib/auth.svelte.ts';
	import type { LayoutProps } from './$types';
	import './layout.css';

	let { children }: LayoutProps = $props();

	onMount(() => {
		void auth.start();
	});
</script>

<svelte:head>
	<title>Stoa workspace</title>
</svelte:head>

<div class="mx-auto min-h-screen max-w-5xl px-6 py-8">
	{@render children()}
</div>
