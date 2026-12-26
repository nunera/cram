<script lang="ts">
	import Button from '#lib/dx/Button.svelte';
	import type { Quiz } from '#lib/api/bindings.ts';
	import { api } from '#lib/api/client.ts';
	import { message, type CourseStore } from '#lib/api/events.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { deleteWords } from './quizdelete.ts';

	/**
	 * Asks before a quiz is deleted, in place of what opened it (by `name` on a list): Delete, or Keep (Esc), which has
	 * the focus. `ondeleted` runs just before the quiz leaves the screens showing it.
	 */
	let {
		store,
		quiz,
		name,
		onkeep,
		ondeleted
	}: { store: CourseStore; quiz: Quiz; name?: string; onkeep: () => void; ondeleted: () => void } = $props();
	const words = $derived(deleteWords(quiz, name));
	let deleting = $state(false);
	let root = $state<HTMLElement>();
	$effect(() => root?.querySelector<HTMLElement>('[data-keep]')?.focus());

	async function remove() {
		deleting = true;
		try {
			await api.deleteQuiz(quiz.id);
			ondeleted();
			store.removeQuiz(quiz.id);
		} catch (e) {
			ui.say(`Couldn’t delete the quiz: ${message(e)}`);
		} finally {
			deleting = false;
		}
	}
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
	class="confirm"
	role="group"
	aria-label={`Delete ${name ?? quiz.title}`}
	aria-describedby={`ask-${quiz.id}`}
	bind:this={root}
	onkeydown={(e) => {
		if (e.key !== 'Escape' || deleting) return;
		e.preventDefault();
		e.stopPropagation();
		onkeep();
	}}
>
	<p class="q" id={`ask-${quiz.id}`}>
		<strong>{words.ask}</strong>
		{#if words.note}<span class="dx-hint">{words.note}</span>{/if}
	</p>
	<span class="acts">
		<Button variant="secondary" busy={deleting} disabled={deleting} onclick={remove}>{deleting ? 'Deleting…' : 'Delete'}</Button>
		<Button variant="quiet" data-keep disabled={deleting} onclick={onkeep}>Keep</Button>
	</span>
</div>

<style>
	.confirm {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px 16px;
	}
	.q {
		flex: 1 1 24ch;
		min-inline-size: 0;
		display: grid;
		gap: 2px;
		margin: 0;
	}
	.q strong {
		font-weight: 500;
	}
	.acts {
		display: flex;
		gap: 4px;
		margin-inline-start: auto;
	}
</style>
