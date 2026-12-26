<script lang="ts" module>
	/** What is done on the question so far: it is drawn afresh when the dock opens again or shows another tab. */
	let started: { id: string; marks: ChoiceMarks; response: string; sure: number | null; note: string } | null = null;
</script>

<script lang="ts">
	import { untrack } from 'svelte';
	import Check from '@lucide/svelte/icons/check';
	import Minus from '@lucide/svelte/icons/minus';
	import X from '@lucide/svelte/icons/x';
	import LifeBuoy from '@lucide/svelte/icons/life-buoy';
	import Button from '#lib/dx/Button.svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import Markdown from '#lib/components/Markdown.svelte';
	import ChoiceList from '#lib/components/study/ChoiceList.svelte';
	import { crossKey, crossOut, pickOne, type ChoiceMarks } from '#lib/components/study/crossout.ts';
	import LikeThisMenu from '#lib/components/levels/LikeThisMenu.svelte';
	import SureRail, { nudge } from '#lib/components/study/SureRail.svelte';
	import type { PrimingAnswer, PrimingFeedback, PrimingQuestion } from '#lib/api/bindings.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import TypedChoice from '#lib/components/comfort/TypedChoice.svelte';
	import { comfort } from '#lib/comfort/comfort.svelte.ts';
	import { matchTyped } from '#lib/comfort/typed.ts';
	import { verdictWord } from '#lib/comfort/calm.ts';

	/**
	 * One Find what you know question, on two slides. The question slide: click a choice or press 1–9 to pick it (it
	 * can change; Shift 1–9 or the button at its end crosses it out; a number question takes a field), set how sure on
	 * the rail (← → or a click), then Check (Enter). "Not sure" (N) and "I haven't learned this yet" (0) answer at once,
	 * with no how-sure. The feedback slide: right or not quite, the right choice next to the pick and why, and an
	 * optional note on what they knew and didn't (the tutor reads it; Enter is a new line there, Ctrl Enter goes on),
	 * then Next (Enter). "I'm struggling with this" works on both slides and can be taken back: the question is fine,
	 * its unit moves up the plan and the tutor starts there. The ⋯ beside it flags a bad question ("Flag: wrong or
	 * unclear", `onflag`): it goes, never counts and is never asked again. `compact` lays it out for a side dock. Keyed
	 * by question id, so every question starts fresh. With Typed answers on, a choice question is typed and matched to
	 * its choices; with no agent mid-session, an answer that can't be matched for sure asks which of the choices it fits
	 * was meant (all of them when it fits none).
	 */
	let {
		question: q,
		feedback,
		busy,
		compact = false,
		onanswer,
		onnext,
		onstruggling,
		onflag
	}: {
		question: PrimingQuestion;
		feedback: PrimingFeedback | null;
		busy: 'answer' | 'next' | 'struggling' | 'flag' | null;
		compact?: boolean;
		onanswer: (a: PrimingAnswer) => void;
		onnext: (note: string) => void;
		onstruggling: (on: boolean) => void;
		onflag: () => void;
	} = $props();

	const was = untrack(() => (started?.id === q.id ? started : null));
	let marks = $state<ChoiceMarks>(was?.marks ?? { picks: [], out: [] });
	let response = $state(was?.response ?? '');
	let sure = $state<number | null>(was?.sure ?? null);
	let note = $state(was?.note ?? '');
	$effect(() => void (started = { id: q.id, marks, response, sure, note }));
	let noting = $state(false);
	let field = $state<HTMLInputElement>();
	let root = $state<HTMLElement>();
	const shownAt = Date.now();

	const choice = $derived(q.kind === 'mcq' || q.kind === 'trueFalse');
	const typing = $derived(choice && comfort.typedAnswers);
	/** Typed answers: the choices a typed answer might mean, to pick from, after it couldn't be matched for sure */
	let which = $state<number[] | null>(null);
	let meant = $state<ChoiceMarks>({ picks: [], out: [] });
	const answer = $derived(typing && which ? String(which[meant.picks[0]] ?? '') : choice && !typing ? String(marks.picks[0] ?? '') : response.trim());
	const ready = $derived(answer !== '' && sure !== null);
	const hint = $derived(
		answer === '' ? (typing ? (which ? 'Pick the one you meant' : 'Type the answer') : choice ? `Pick one with a click or 1–${Math.min(9, q.choices.length)}, Shift crosses out` : 'Type the number') : sure === null ? 'Now set how sure you are (← →)' : 'Enter checks'
	);
	/** A response or key as the learner saw it: the choice for mcq/true-false, else the number. */
	const shown = (raw: string) => (choice ? (q.choices[Number(raw)] ?? raw) : raw);
	const noteAsk = $derived(
		feedback?.notSure
			? { label: 'What part were you unsure about?', holder: 'e.g. I remembered the formula but not which way round it goes' }
			: feedback?.dontKnow
				? { label: 'What have you seen of this?', holder: 'e.g. I’ve heard the name but never worked one out' }
				: { label: 'What did you know, and what didn’t you?', holder: 'e.g. I knew the quotient rule but mixed up the order of the terms' }
	);

	$effect(() => {
		if (field && !feedback && matchMedia('(pointer: fine)').matches) field.focus();
	});

	function check() {
		if (!ready || busy || feedback) return;
		let given = answer;
		if (typing && !which) {
			const m = matchTyped(answer, q.choices);
			if (m.kind === 'unsure') {
				which = m.candidates.length ? m.candidates : q.choices.map((_, i) => i);
				meant = { picks: [], out: [] };
				return;
			}
			given = String(m.index);
		}
		onanswer({ questionId: q.id, response: given, sure, dontKnow: false, notSure: false, elapsedMs: Date.now() - shownAt });
	}
	function pass(kind: 'notSure' | 'dontKnow') {
		if (busy || feedback) return;
		onanswer({ questionId: q.id, response: '', dontKnow: kind === 'dontKnow', notSure: kind === 'notSure', elapsedMs: Date.now() - shownAt });
	}
	function next() {
		if (busy || !feedback) return;
		onnext(note.trim());
	}

	/** The note's own keys: Enter is a new line, Ctrl/Cmd Enter goes on, Esc leaves it. */
	function noteKey(e: KeyboardEvent) {
		if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
			e.preventDefault();
			next();
		} else if (e.key === 'Escape') {
			e.preventDefault();
			(e.currentTarget as HTMLElement).blur();
		}
	}

	/**
	 * The button clicked last, or the one this question came up from (Continue, Next, the tab): it still has the focus,
	 * but it is done with, so Enter is the question's. Tab hands every button its own Enter back.
	 */
	let clicked: Element | null = document.activeElement;
	function key(e: KeyboardEvent) {
		if (e.key === 'Tab') clicked = null;
		if (ui.palette || e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented || e.repeat) return;
		const t = e.target as HTMLElement;
		if (t.closest('[role="dialog"]')) return;
		if (t.tagName === 'TEXTAREA' || t.isContentEditable || (t.tagName === 'INPUT' && t !== field)) return;
		if (e.key === 'Enter') {
			// a button outside the choices keeps its own Enter, but not one just clicked
			if (t.tagName === 'BUTTON' && t !== clicked && !t.closest('.choices')) return;
			e.preventDefault();
			if (feedback) next();
			else check();
			return;
		}
		if (feedback || t === field || t.getAttribute('role') === 'slider') return;
		const out = choice && !typing ? crossKey(e, q.choices.length) : null;
		if (out !== null) {
			e.preventDefault();
			marks = crossOut(marks, out);
		} else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
			e.preventDefault();
			sure = nudge(sure, e.key === 'ArrowRight' ? 1 : -1);
		} else if (e.key === 'n' || e.key === 'N') {
			e.preventDefault();
			pass('notSure');
		} else if (e.key === '0') {
			e.preventDefault();
			pass('dontKnow');
		} else if (choice && !typing && /^[1-9]$/.test(e.key) && Number(e.key) <= q.choices.length) {
			e.preventDefault();
			marks = pickOne(marks, Number(e.key) - 1);
		}
	}
</script>

<svelte:window onkeydown={key} onpointerdown={(e) => (clicked = (e.target as Element).closest('button'))} />

<article class="q" class:compact bind:this={root} in:dissolve={{ duration: 200 }} aria-busy={!!busy || undefined}>
	<header class="top">
		<p class="dx-label about">From <span class="unit">{q.unitTitle}</span></p>
		<button
			type="button"
			class="struggle dx-dith"
			class:on={q.struggling}
			aria-pressed={q.struggling}
			disabled={busy === 'struggling'}
			title={q.struggling ? 'This unit is marked: the plan teaches it earlier and the tutor starts here. Press again to take the mark off the unit.' : 'Tell CRAM this unit is hard for you: the plan teaches it earlier and the tutor starts here'}
			onclick={() => onstruggling(!q.struggling)}
		>
			<LifeBuoy size={14} aria-hidden="true" />
			<span>{q.struggling ? 'Struggling with this unit' : 'I’m struggling with this'}</span>
		</button>
		<LikeThisMenu {onflag} />
	</header>

	<div class="prompt" class:small={!!feedback}><Markdown text={q.prompt} /></div>

	{#if !feedback}
		{#if typing && which}
			<p class="dx-hint">{which.length < q.choices.length ? 'That fits more than one choice.' : 'That isn’t one of the choices as written.'} Which did you mean?</p>
			<ChoiceList choices={which.map((i) => q.choices[i])} bind:marks={meant} disabled={!!busy} label="Which did you mean?" />
			<button type="button" class="dx-link retype" onclick={() => (which = null)}>Type it again</button>
		{:else if typing}
			<TypedChoice choices={q.choices} bind:value={response} disabled={!!busy} autofocus={matchMedia('(pointer: fine)').matches} onenter={check} />
		{:else if choice}
			<ChoiceList choices={q.choices} bind:marks disabled={!!busy} label="Pick one" />
		{:else}
			<input bind:this={field} class="dx-input big num" bind:value={response} inputmode="decimal" placeholder="A number" aria-label="Your answer" autocomplete="off" disabled={!!busy} />
		{/if}

		<SureRail bind:value={sure} disabled={!!busy} />

		<div class="row">
			<Button variant="primary" size={compact ? 'md' : 'lg'} busy={busy === 'answer'} disabled={!ready || !!busy} onclick={check}>Check <kbd class="k">enter</kbd></Button>
			<span class="dx-hint">{hint}</span>
		</div>

		<div class="skips">
			<button type="button" class="pass dx-dith" disabled={!!busy} onclick={() => pass('notSure')}><kbd>N</kbd><span>Not sure</span></button>
			<button type="button" class="pass dx-dith" disabled={!!busy} onclick={() => pass('dontKnow')}><kbd>0</kbd><span>I haven’t learned this yet</span></button>
		</div>
	{:else}
		<section class="after" in:dissolve={{ duration: 160 }}>
			<p class="verdict" class:right={feedback.correct} class:wrong={!feedback.correct && !feedback.dontKnow && !feedback.notSure} role="status">
				{#if feedback.dontKnow}
					<Minus size={16} aria-hidden="true" /> Not learned yet
				{:else if feedback.notSure}
					<Minus size={16} aria-hidden="true" /> Not sure
				{:else if feedback.correct}
					<Check size={16} aria-hidden="true" /> Right
				{:else}
					<X size={16} aria-hidden="true" /> {verdictWord(false, comfort.calm)}
				{/if}
				{#if feedback.sure}<span class="said dx-label">· you said {feedback.sure} / 10</span>{/if}
			</p>
			{#if choice}
				<ChoiceList choices={q.choices} marks={{ picks: feedback.response === '' ? [] : [Number(feedback.response)], out: marks.out }} right={Number(feedback.answer)} revealed />
			{:else}
				<p class="nums">
					<span class="dx-label">You</span><span class="num">{feedback.response || '—'}</span>
					<span class="dx-label">Answer</span><span class="num">{shown(feedback.answer)}</span>
				</p>
			{/if}
			{#if feedback.explanation.trim()}<div class="why"><Markdown text={feedback.explanation} /></div>{/if}
			{#if !feedback.correct && (feedback.sure ?? 0) >= 8}<p class="dx-hint">You were sure about this one: the tutor starts here.</p>{/if}
			<label class="note">
				<span class="dx-label">{noteAsk.label} <span class="dx-faint">(optional)</span></span>
				<textarea
					class="dx-textarea"
					bind:value={note}
					rows={compact ? 2 : 3}
					maxlength="2000"
					placeholder={noteAsk.holder}
					disabled={!!busy}
					onkeydown={noteKey}
					onfocus={() => (noting = true)}
					onblur={() => (noting = false)}
				></textarea>
			</label>
		</section>
		<div class="row">
			<Button variant="primary" size={compact ? 'md' : 'lg'} busy={busy === 'next'} disabled={!!busy} onclick={next}>Next <kbd class="k">{noting ? 'ctrl enter' : 'enter'}</kbd></Button>
			{#if noting}<span class="dx-hint">Enter is a new line · Esc done</span>{/if}
		</div>
	{/if}
</article>

<style>
	/* one track that never grows past the dock: a wide formula scrolls in its own block, and the top-right controls stay
	   in view */
	.q {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 20px;
		min-inline-size: 0;
	}
	.q.compact {
		gap: 14px;
	}
	.top {
		display: flex;
		align-items: center;
		gap: 12px;
	}
	.about {
		flex: 1;
		min-inline-size: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.unit {
		color: var(--dx-ink-2);
	}
	.struggle {
		position: relative;
		isolation: isolate;
		flex: none;
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-block-size: 30px;
		padding: 0 10px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: none;
		color: var(--dx-ink-2);
		font-family: var(--dx-mono);
		font-size: 11px;
		cursor: pointer;
	}
	.struggle.on {
		border-color: var(--dx-accent);
		color: var(--dx-ink);
	}
	.prompt {
		overflow-x: auto;
		font-size: 21px;
		line-height: 1.4;
		color: var(--dx-ink);
		text-wrap: pretty;
	}
	.compact .prompt {
		font-size: 17px;
	}
	.prompt.small {
		font-size: 16px;
		color: var(--dx-ink-2);
	}
	.big {
		font-size: 22px;
		min-block-size: 52px;
	}
	.retype {
		justify-self: start;
		font-size: 13px;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 14px;
	}
	.k {
		margin-inline-start: 6px;
		color: inherit;
		border-color: currentColor;
		opacity: 0.6;
	}
	/* "Not sure" and "I haven't learned this yet": real answers, side by side, the same size */
	.skips {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 8px;
	}
	.compact .skips {
		grid-template-columns: 1fr;
	}
	.pass {
		position: relative;
		isolation: isolate;
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 10px;
		min-block-size: var(--dx-tap);
		padding: 8px 12px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: var(--dx-pane-solid);
		color: var(--dx-ink-2);
		font-family: var(--dx-mono);
		font-size: 12px;
		cursor: pointer;
	}
	.pass:disabled,
	.struggle:disabled {
		opacity: 0.55;
		cursor: default;
	}
	.after {
		display: grid;
		gap: 14px;
	}
	.verdict {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px;
		margin: 0;
		font-family: var(--dx-mono);
		font-size: 13px;
		text-transform: uppercase;
		letter-spacing: 0.04em;
		color: var(--dx-ink-2);
	}
	.verdict.right {
		color: var(--dx-right-ink);
	}
	.verdict.wrong {
		color: var(--dx-wrong-ink);
	}
	.said {
		text-transform: none;
		letter-spacing: 0;
	}
	.nums {
		display: grid;
		grid-template-columns: auto 1fr;
		gap: 4px 14px;
		margin: 0;
		font-size: 17px;
	}
	.why {
		padding-inline-start: 12px;
		border-inline-start: 1px solid var(--dx-line-3);
		font-size: 15px;
		line-height: 1.5;
		color: var(--dx-ink-2);
	}
	.note {
		display: grid;
		gap: 6px;
	}
	@media (max-width: 600px) {
		.prompt {
			font-size: 18px;
		}
		.skips {
			grid-template-columns: 1fr;
		}
	}
</style>
