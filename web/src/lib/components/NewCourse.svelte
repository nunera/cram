<script lang="ts">
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import ArrowRight from '@lucide/svelte/icons/arrow-right';
	import Keyboard from '@lucide/svelte/icons/keyboard';
	import Mic from '@lucide/svelte/icons/mic';
	import { tick, untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import Button from '#lib/dx/Button.svelte';
	import { api } from '#lib/api/client.ts';
	import { live, message } from '#lib/api/events.svelte.ts';
	import type { Course } from '#lib/api/bindings.ts';
	import { fromInputs } from '#lib/format.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import CheckStep from './newcourse/CheckStep.svelte';
	import ExamStep from './newcourse/ExamStep.svelte';
	import MaterialStep from './newcourse/MaterialStep.svelte';
	import NameStep from './newcourse/NameStep.svelte';
	import StudyStep from './newcourse/StudyStep.svelte';
	import TellStep from './newcourse/TellStep.svelte';
	import { buildPath, watchBuild } from './newcourse/building.svelte.ts';
	import { estimate } from './newcourse/build-state.ts';
	import { Draft } from './newcourse/draft.svelte.ts';

	/**
	 * New course, one question per screen with progress dots and Back / Next: tell omp about it (voice or
	 * typing), the name, the material, the exam, videos and pace, then check and Build with omp. Build makes the
	 * course, sends the material, starts the builder and opens its quiet full-screen view (`/c/<id>/building`).
	 * `embedded` is Home's first run; otherwise it sits in the New course sheet and `onclose` closes it.
	 */
	let { onclose, embedded = false }: { onclose?: () => void; embedded?: boolean } = $props();

	const draft = new Draft();
	const STEPS = [
		{ title: 'Tell CRAM about this course', hint: 'Tap the mic and just talk: the class, the exam, what worries you. CRAM picks out the rest.', next: 'the name' },
		{ title: 'What’s the course called?', hint: 'The code and what it’s about.', next: 'your material' },
		{ title: 'What should CRAM read?', hint: 'Slides, notes, photos of the board, links. Anything helps.', next: 'the exam' },
		{ title: 'When is the exam?', hint: 'CRAM plans every day back from it.', next: 'how you study' },
		{ title: 'How do you want to study?', hint: 'Pick what suits you. You can change all of it later.', next: 'check and build' },
		{ title: 'Check it, then build', hint: '', next: '' }
	];
	const LAST = STEPS.length - 1;

	let step = $state(0);
	/** The Tell step is typed rather than talked (its foot button switches), and whether talking can work here. */
	let tellTyping = $state(false);
	let tellCanTalk = $state(true);
	let heading = $state<HTMLElement>();
	let busy = $state<'' | 'course' | 'material' | 'build'>('');
	let error = $state<string | null>(null);
	let made: Course | null = null;

	const agentOff = $derived(live.agent.value?.available === false);
	/** Without agents nothing can hear: the flow starts at the name. */
	const first = $derived(agentOff ? 1 : 0);
	$effect(() => {
		if (step < first) step = first;
	});
	// omp's answer can arrive after the first step is left: what it heard fills the later questions then
	$effect(() => {
		if (draft.heard && step > 0) untrack(() => draft.applyHeard());
	});
	const examAt = $derived(draft.examOn ? fromInputs(draft.examDay, draft.examTime) : null);
	const blocked = $derived.by((): string | null => {
		if (step === 1 && !draft.title.trim()) return 'Give it a name first.';
		if (step === 3 && examAt !== null && examAt <= Date.now()) return 'Pick an exam day ahead.';
		return null;
	});
	const minutesToBuild = $derived(estimate(draft.files.filter((f) => !f.error).length, draft.links.length, draft.videos !== 'off'));

	async function go(to: number) {
		if (to === step || busy) return;
		if (step === 0) draft.applyHeard();
		step = Math.max(first, Math.min(LAST, to));
		error = null;
		await tick();
		// the name step focuses its field; elsewhere the new question is focused so it is read out
		if (step !== 1) heading?.focus();
	}

	function next() {
		if (blocked) return;
		if (step === LAST) void build();
		else void go(step + 1);
	}

	function key(e: KeyboardEvent) {
		const t = e.target as HTMLElement;
		// Enter in a one-line field moves on; fields inside their own small form (a link, a fix) submit that instead
		if (e.key === 'Enter' && t instanceof HTMLInputElement && !t.closest('form') && t.type !== 'checkbox') {
			e.preventDefault();
			next();
		}
	}

	async function build() {
		if (busy || blocked) return;
		error = null;
		try {
			if (!made) {
				busy = 'course';
				const c = await api.createCourse({
					title: draft.title.trim(),
					subject: draft.subject.trim(),
					examAt,
					examLabel: draft.examOn ? draft.examLabel.trim() || 'Exam' : 'Study deadline',
					settings: null,
					visibility: draft.visibility
				});
				const changed = !draft.flashcards || !draft.pretest;
				made = changed ? await api.patchCourse(c.id, { settings: { ...c.settings, flashcards: draft.flashcards, pretest: draft.pretest } }) : c;
			}
			const course = made;
			busy = 'material';
			const failed = await draft.send(course.id);
			if (failed) {
				error = `${failed === 1 ? 'One thing' : `${failed} things`} didn’t go. Remove ${failed === 1 ? 'it' : 'them'} on the material step, or try again.`;
				busy = '';
				return;
			}
			void live.courses.load();
			if (agentOff) {
				ui.say('Course made. The agents are off, so add units on the map by hand, or build it once they’re on.');
				onclose?.();
				await goto(`/c/${course.id}`);
				return;
			}
			busy = 'build';
			const chat = await api.build(course.id, draft.instructions, { videos: draft.videos, cardKinds: draft.kinds, effort: draft.effort });
			watchBuild(course.id, chat.id, course.title);
			ui.dock.show(course.id, chat.id);
			live.course(course.id).upsertChat(chat);
			onclose?.();
			await goto(buildPath(course.id));
		} catch (err) {
			error = message(err);
		}
		busy = '';
	}

	const busyLabel = $derived(busy === 'course' ? 'Making the course…' : busy === 'material' ? 'Sending your material…' : busy === 'build' ? 'Starting the build…' : '');
	const s = $derived(STEPS[step]);
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="flow" class:embedded onkeydown={key}>
	<nav class="dots" aria-label={`Step ${step - first + 1} of ${STEPS.length - first}`}>
		{#each STEPS as st, i (st.title)}
			{#if i >= first}
				<button type="button" class:done={i < step} class:on={i === step} aria-label={`Step ${i - first + 1}: ${st.title}`} aria-current={i === step ? 'step' : undefined} disabled={i > step || !!busy} onclick={() => go(i)}></button>
			{/if}
		{/each}
		<span class="count dx-label" aria-hidden="true">{step - first + 1} / {STEPS.length - first}</span>
	</nav>

	<header class="head">
		<h1 class="big" tabindex="-1" bind:this={heading}>{s.title}</h1>
		{#if step === LAST}
			<p class="hint dx-soft">CRAM reads everything and builds your map: about {minutesToBuild} minutes. You don’t have to watch.</p>
		{:else if s.hint}
			<p class="hint dx-soft">{s.hint}</p>
		{/if}
	</header>

	<div class="body">
		{#if step === 0}
			<TellStep {draft} bind:typing={tellTyping} bind:canTalk={tellCanTalk} />
		{:else if step === 1}
			<NameStep {draft} />
		{:else if step === 2}
			<MaterialStep {draft} />
		{:else if step === 3}
			<ExamStep {draft} />
		{:else if step === 4}
			<StudyStep {draft} />
		{:else}
			<CheckStep {draft} goto={go} />
		{/if}
	</div>

	{#if error}
		<div class="dx-error" role="alert">
			<span>{error}</span>
			{#if step === LAST}<button type="button" class="dx-link" onclick={build}>Try again</button>{/if}
		</div>
	{/if}
	{#if step === LAST && agentOff}<p class="dx-hint">The agents are off: the course and your material are saved, and you add units by hand until they’re on.</p>{/if}

	<div data-footer class="foot">
		{#if step > first}
			<Button variant="quiet" size="lg" onclick={() => go(step - 1)} disabled={!!busy}>
				{#snippet icon()}<ArrowLeft />{/snippet}
				Back
			</Button>
		{:else if step === 0 && tellCanTalk}
			<!-- the way to type sits where Back would be; the sheet's own close cancels -->
			<Button variant="quiet" size="lg" onclick={() => (tellTyping = !tellTyping)} aria-label={tellTyping ? 'Talk instead' : 'Type instead'}>
				{#snippet icon()}{#if tellTyping}<Mic />{:else}<Keyboard />{/if}{/snippet}
				<span class="say">{tellTyping ? 'Talk instead' : 'Type instead'}</span>
			</Button>
		{:else if onclose}
			<Button variant="quiet" size="lg" onclick={onclose}>Cancel</Button>
		{/if}
		<span class="grow"></span>
		{#if blocked}<span class="dx-faint note">{blocked}</span>{:else if step === 0}<span class="dx-faint note">You can change all of it later</span>{:else if s.next}<span class="dx-faint note">Next: {s.next}</span>{/if}
		{#if step === LAST}
			<Button variant="primary" size="lg" onclick={build} disabled={!!blocked} busy={!!busy}>{busyLabel || (agentOff ? 'Make the course' : 'Build the course')}</Button>
		{:else}
			<Button variant="primary" size="lg" onclick={next} disabled={!!blocked}>
				{step === 0 ? (draft.transcript.trim() ? 'Looks right' : 'Skip') : 'Next'}
				<ArrowRight />
			</Button>
		{/if}
	</div>
</div>

<style>
	.flow {
		display: flex;
		flex-direction: column;
		gap: 22px;
	}
	.dots {
		display: flex;
		align-items: center;
		gap: 6px;
	}
	.dots button {
		inline-size: 8px;
		block-size: 8px;
		padding: 0;
		border: 0;
		border-radius: 1px;
		background: var(--dx-line-2);
		cursor: pointer;
		transition:
			inline-size 220ms var(--dx-ease),
			background-color 220ms var(--dx-ease);
	}
	.dots button:disabled {
		cursor: default;
	}
	.dots button:not(:disabled):hover {
		background-color: var(--dx-ink-2);
	}
	.count {
		margin-inline-start: 8px;
		font-variant-numeric: tabular-nums;
	}
	.dots button.done {
		background: var(--dx-ink-3);
	}
	.dots button.on {
		position: relative;
		isolation: isolate;
		inline-size: 28px;
		background: color-mix(in oklch, var(--dx-accent) 55%, transparent);
	}
	.dots button.on::before {
		content: '';
		position: absolute;
		inset: 0;
		z-index: -1;
		background: var(--dx-accent);
		mask: var(--dx-dot-on-mask) left bottom / var(--dx-dot-on-size) repeat-x;
	}
	.head {
		display: grid;
		gap: 8px;
	}
	.big {
		margin: 0;
		font: 600 36px / 1.1 var(--dx-sans);
		letter-spacing: -0.025em;
		text-wrap: balance;
		outline: none;
	}
	.hint {
		margin: 0;
		font-size: 16px;
		line-height: 1.45;
	}
	.body {
		display: flex;
		flex-direction: column;
		gap: 18px;
		min-block-size: 200px;
	}
	.foot {
		position: sticky;
		z-index: 3;
		inset-block-end: 0;
		display: flex;
		align-items: center;
		gap: 12px;
		margin-block-start: 4px;
		padding-block: 14px;
		border-block-start: 1px solid var(--dx-line);
		background: color-mix(in oklch, var(--dx-pane-solid) 88%, transparent);
	}
	.foot :global(.btn svg) {
		inline-size: 16px;
		block-size: 16px;
	}
	.grow {
		flex: 1;
	}
	.note {
		font-size: 13.5px;
	}
	@media (max-width: 760px) {
		/* the foot (and the mic above it) sit at the bottom of the screen, under the thumb */
		.flow {
			min-block-size: calc(100dvh - 130px);
		}
		.body {
			flex: 1;
		}
		.big {
			font-size: 28px;
		}
		.hint {
			font-size: 15px;
		}
		.note,
		.say {
			display: none;
		}
		.foot {
			padding-block: 10px calc(10px + env(safe-area-inset-bottom));
		}
		.foot :global(.btn.primary) {
			flex: 1;
		}
	}
</style>
