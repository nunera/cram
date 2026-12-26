<script lang="ts">
	import X from '@lucide/svelte/icons/x';
	import Button from '#lib/dx/Button.svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import Wave from '#lib/components/newcourse/Wave.svelte';
	import type { Speech } from '#lib/speech/speech.svelte.ts';
	import type { ListenPhase } from './listen.ts';

	/**
	 * The composer's mic, full screen: the dithered wave moving with the voice (`level`, 0 to
	 * 1; reduced motion holds it still), "Listening… 0:23", the words as they arrive, Cancel and Done. Done stops and
	 * waits for the last words to be written down; Esc, the × and Cancel discard. It sits over the whole window, the
	 * focus held inside and given back on close.
	 */
	let { speech, said, level, phase, ondone, oncancel }: { speech: Speech; said: string[]; level: number; phase: ListenPhase; ondone: () => void; oncancel: () => void } =
		$props();

	let box = $state<HTMLElement>();
	const clock = $derived(`${Math.floor(speech.seconds / 60)}:${String(speech.seconds % 60).padStart(2, '0')}`);
	const writing = $derived(phase === 'transcribing');

	$effect(() => {
		const back = document.activeElement as HTMLElement | null;
		box?.querySelector<HTMLElement>('[data-done]')?.focus();
		return () => back?.focus?.();
	});

	function key(e: KeyboardEvent) {
		if (e.key === 'Escape') {
			e.stopPropagation();
			oncancel();
			return;
		}
		if (e.key !== 'Tab' || !box) return;
		const f = [...box.querySelectorAll<HTMLElement>('button:not(:disabled)')];
		const i = f.indexOf(document.activeElement as HTMLElement);
		const to = e.shiftKey ? (i <= 0 ? f.length - 1 : i - 1) : (i + 1) % f.length;
		e.preventDefault();
		f[to]?.focus();
	}
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div bind:this={box} class="listen" role="dialog" aria-modal="true" aria-label="Dictation" tabindex="-1" onkeydown={key} transition:dissolve={{ duration: 180 }}>
	<header class="bar">
		<button type="button" class="dx-icon" aria-label="Cancel" title="Cancel (Esc)" onclick={oncancel}><X /></button>
	</header>
	<div class="hero"><Wave energy={writing ? 0.15 : 0.3 + 0.7 * level} /></div>
	<div class="mid">
		<p class="state" aria-live="polite">
			{#if writing}{speech.status ?? 'Writing down the last words…'}
			{:else if speech.preparing}{speech.status ?? 'Getting the mic ready…'}
			{:else}<i class="dot" aria-hidden="true"></i>Listening… <span class="time">{clock}</span>{/if}
		</p>
		<p class="words">
			{#if said.length || speech.arriving}{said.join(' ')} <span class="arriving">{speech.arriving}</span>
			{:else}<span class="dx-faint">Say it. The words show here.</span>{/if}
		</p>
		{#if speech.error}<p class="dx-error" role="alert"><span>{speech.error}</span></p>{/if}
	</div>
	<div class="foot" role="group" aria-label="Actions">
		<Button variant="quiet" size="lg" onclick={oncancel}>Cancel</Button>
		<Button variant="primary" size="lg" data-done busy={writing} onclick={ondone}>Done</Button>
	</div>
</div>

<style>
	.listen {
		position: fixed;
		inset: 0;
		z-index: 70;
		display: grid;
		grid-template-rows: auto minmax(120px, 34vh) minmax(0, 1fr) auto;
		background: var(--dx-ground);
		outline: none;
	}
	.bar {
		display: flex;
		justify-content: flex-end;
		padding: 14px 18px 0;
	}
	.hero {
		position: relative;
	}
	.mid {
		display: flex;
		flex-direction: column;
		align-items: center;
		gap: 18px;
		padding: 18px 24px 0;
		overflow: auto;
		text-align: center;
	}
	.state {
		display: inline-flex;
		align-items: center;
		gap: 0.55em;
		margin: 0;
		color: var(--dx-ink-2);
		font-weight: 500;
		font-size: 15px;
	}
	.dot {
		inline-size: 0.55em;
		block-size: 0.55em;
		border-radius: 999px;
		background: var(--dx-chat);
		box-shadow: 0 0 0 0.3em color-mix(in oklch, var(--dx-chat) 22%, transparent);
		animation: beat 1.4s ease-in-out infinite;
	}
	.time {
		color: var(--dx-ink);
		font-family: var(--dx-mono);
		font-variant-numeric: tabular-nums;
	}
	.words {
		margin: 0;
		max-inline-size: 640px;
		font-size: 21px;
		line-height: 1.55;
		text-wrap: pretty;
	}
	.arriving {
		color: var(--dx-ink-3);
	}
	.foot {
		display: flex;
		justify-content: space-between;
		gap: 12px;
		padding: 0 28px 26px;
	}
	@keyframes beat {
		50% {
			box-shadow: 0 0 0 0.12em color-mix(in oklch, var(--dx-chat) 10%, transparent);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.dot {
			animation: none;
		}
	}
	:global([data-motion='reduce']) .dot {
		animation: none;
	}
</style>
