<script lang="ts" module>
	/**
	 * What is done on each question so far, by its id. Its card is drawn afresh when the dock opens again or shows
	 * another chat, and once answered (from above the message box to its place in the chat).
	 */
	const started = new Map<string, { marks: ChoiceMarks; typed: string; sure: number | null; thinking: string }>();
</script>

<script lang="ts">
	import { untrack } from 'svelte';
	import Check from '@lucide/svelte/icons/check';
	import X from '@lucide/svelte/icons/x';
	import Flag from '@lucide/svelte/icons/flag';
	import LifeBuoy from '@lucide/svelte/icons/life-buoy';
	import Button from '#lib/dx/Button.svelte';
	import Markdown from '#lib/components/Markdown.svelte';
	import { asCode, codeTyping, isCode } from '#lib/codetype.ts';
	import ChoiceList from '#lib/components/study/ChoiceList.svelte';
	import { crossKey, crossOut, pickOne, type ChoiceMarks } from '#lib/components/study/crossout.ts';
	import SureRail, { nudge } from '#lib/components/study/SureRail.svelte';
	import Thinking from '#lib/components/study/Thinking.svelte';
	import { api } from '#lib/api/client.ts';
	import { message } from '#lib/api/events.svelte.ts';
	import JustTellMe from './JustTellMe.svelte';
	import LikeThisMenu from '#lib/components/levels/LikeThisMenu.svelte';
	import type { LikeWay, StuckRung, Widget, WidgetKind, WidgetReply } from '#lib/api/bindings.ts';
	import TypedChoice from '#lib/components/comfort/TypedChoice.svelte';
	import { comfort } from '#lib/comfort/comfort.svelte.ts';
	import { matchTyped } from '#lib/comfort/typed.ts';
	import { verdictWord } from '#lib/comfort/calm.ts';

	/**
	 * An agent's inline question (`ask_learner`). A choice question: click a choice or press 1–9 to pick it (it can
	 * change until Check; Shift 1–9 or the button at its end crosses it out), set how sure on the rail when the card
	 * asks (← → move it), then Check or Enter. Typed and explain-back questions (courses that ask mixed types) take a
	 * text box and Ctrl Enter. The server grades the answer with the tutor's kept key and the card shows it at once:
	 * Right or Not quite, the right choice next to the pick, and the tutor's why. "I'm stuck" sends no answer but the
	 * next rung of help (`rung`: hint, then the next step, then the solution), with any work so far. `tellChat` (the
	 * tutor's latest open question) adds "Just tell me" under it: the tutor explains outright, then asks one check.
	 * Once answered, its ⋯ also flags it as wrong or unclear (it stops counting toward levels and readiness), and
	 * unflags it. With Typed answers on, a choice question is typed: the choice it matches for sure is sent as the
	 * pick, anything else as typed, for the tutor to judge. Keyed by question id, so a new question starts clean.
	 */
	let { widget, rung = 'hint', tellChat }: { widget: Widget; rung?: StuckRung; tellChat?: string } = $props();

	const RUNG: Record<StuckRung, { button: string; asked: string }> = {
		hint: { button: 'I’m stuck: hint', asked: 'You asked for a hint' },
		step: { button: 'I’m stuck: next step', asked: 'You asked for the next step' },
		solution: { button: 'I’m stuck: solution', asked: 'You asked for the solution' }
	};
	const HEAD: Record<WidgetKind, string> = {
		choice: 'Pick one',
		text: 'Your answer',
		predict: 'Predict first',
		explainBack: 'Explain it back'
	};
	const HOLDER: Record<WidgetKind, string> = {
		choice: '',
		text: 'Type your answer',
		predict: 'What do you expect, before I explain?',
		explainBack: 'In your own words, as if teaching a friend'
	};

	const was = untrack(() => started.get(widget.id));
	let marks = $state<ChoiceMarks>(was?.marks ?? { picks: [], out: [] });
	let typed = $state(was?.typed ?? '');
	let sure = $state<number | null>(was?.sure ?? null);
	let thinking = $state(was?.thinking ?? '');
	$effect(() => void started.set(widget.id, { marks, typed, sure, thinking }));
	let busy = $state<'answer' | 'stuck' | null>(null);
	let error = $state<string | null>(null);
	let sent = $state<WidgetReply | null>(null);

	const reply = $derived(widget.reply ?? sent);
	const picks = $derived(widget.choices.length > 0);
	const typing = $derived(picks && comfort.typedAnswers);
	/** A typed answer to a question with a code block in it: written like in an editor, shown back as code. */
	const code = $derived(!picks && isCode(widget.prompt));
	const answer = $derived.by(() => {
		if (!picks || typing) {
			const m = typing ? matchTyped(typed, widget.choices) : null;
			return m?.kind === 'pick' ? widget.choices[m.index] : typed.trim();
		}
		return marks.picks.length ? widget.choices[marks.picks[0]] : '';
	});
	const needsSure = $derived(widget.askConfidence);
	const ready = $derived(answer.length > 0 && (!needsSure || sure !== null));
	const hint = $derived.by(() => {
		if (!answer) return typing ? 'Type the answer' : picks ? `Pick with 1–${Math.min(9, widget.choices.length)} or a click, Shift crosses out` : 'Ctrl Enter checks';
		if (needsSure && sure === null) return 'Set how sure you are (← →), then check';
		return picks ? 'Enter checks' : 'Ctrl Enter checks';
	});

	// "New one like this" (⋯): made and checked by the server, then asked as a new card under this one; a note in the
	// chat says how it went. Explain-back cards have no key to check a new one against.
	const likeable = $derived(widget.kind !== 'explainBack');
	let making = $state(false);
	let likeError = $state<string | null>(null);
	async function like(way: LikeWay) {
		making = true;
		likeError = null;
		try {
			await api.likeWidget(widget.id, { way });
		} catch (e) {
			likeError = message(e);
		} finally {
			making = false;
		}
	}

	async function flag(on: boolean) {
		likeError = null;
		try {
			await api.flagWidget(widget.id, { flagged: on });
		} catch (e) {
			likeError = message(e);
		}
	}

	async function send(r: WidgetReply, what: 'answer' | 'stuck') {
		if (busy) return;
		busy = what;
		error = null;
		try {
			await api.replyWidget(widget.id, r);
			sent = r;
		} catch (e) {
			error = message(e);
		} finally {
			busy = null;
		}
	}

	function submit() {
		if (!ready || busy) return;
		void send({ answer, confidence: null, sure: needsSure ? sure : null, thinking: thinking.trim() }, 'answer');
	}

	function stuck() {
		void send({ answer, confidence: null, thinking: thinking.trim(), stuck: rung }, 'stuck');
	}

	function key(e: KeyboardEvent) {
		if (e.ctrlKey || e.metaKey || e.altKey) {
			if (e.key === 'Enter') {
				e.preventDefault();
				submit();
			}
			return;
		}
		const t = e.target as HTMLElement;
		if (/^(TEXTAREA|INPUT)$/.test(t.tagName)) return;
		const out = typing ? null : crossKey(e, widget.choices.length);
		if (e.key === 'Enter' && picks) {
			// also from the sure rail: pick, set how sure, Enter checks
			e.preventDefault();
			submit();
		} else if (t.getAttribute('role') === 'slider') {
			return;
		} else if (out !== null) {
			e.preventDefault();
			marks = crossOut(marks, out);
		} else if (picks && !typing && /^[1-9]$/.test(e.key) && Number(e.key) <= widget.choices.length) {
			e.preventDefault();
			marks = pickOne(marks, Number(e.key) - 1);
		} else if (needsSure && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
			e.preventDefault();
			sure = nudge(sure, e.key === 'ArrowRight' ? 1 : -1);
		}
	}
</script>

{#if reply}
	{@const verdict = widget.reply?.correct ?? null}
	{@const pick = widget.choices.indexOf(reply.answer)}
	<div class="card answered dx-pane" aria-label="Answered question">
		<div class="head">
			<p class="dx-label">{typing ? HEAD.text : HEAD[widget.kind]} · {reply.stuck ? 'stuck' : 'answered'}</p>
			{#if likeable || widget.reply}<LikeThisMenu pick={likeable ? like : undefined} busy={making} flagged={!!widget.flagged} onflag={widget.reply ? flag : undefined} />{/if}
		</div>
		{#if likeError}<p class="dx-hint">{likeError}</p>{/if}
		{#if widget.flagged}<p class="flagline" role="status"><Flag size={13} aria-hidden="true" /> Flagged: doesn’t count</p>{/if}
		<div class="prompt"><Markdown text={widget.prompt} /></div>
		{#if reply.stuck}
			<p class="asked"><LifeBuoy size={14} aria-hidden="true" /> {RUNG[reply.stuck].asked}</p>
			{#if reply.answer}<div class="given"><Markdown text={code ? asCode(reply.answer) : reply.answer} /></div>{/if}
		{:else}
			{#if verdict !== null}
				<p class="verdict" class:right={verdict} class:wrong={!verdict} role="status">
					{#if verdict}<Check size={16} aria-hidden="true" /> Right{:else}<X size={16} aria-hidden="true" /> {verdictWord(false, comfort.calm)}{/if}
				</p>
			{:else if !widget.reply}
				<p class="verdict" role="status">Checking…</p>
			{/if}
			{#if picks}
				{#if pick < 0 && reply.answer}<div class="given"><Markdown text={reply.answer} /></div>{/if}
				<ChoiceList choices={widget.choices} marks={{ picks: pick >= 0 ? [pick] : [], out: marks.out }} right={widget.answer ?? null} revealed />
			{:else}
				<div class="given"><Markdown text={code ? asCode(reply.answer) : reply.answer} /></div>
			{/if}
			{#if widget.explanation}<div class="why"><Markdown text={widget.explanation} /></div>{/if}
		{/if}
		{#if reply.sure}<SureRail value={reply.sure} readonly label="How sure you were" />{/if}
		{#if reply.thinking}<Thinking value={reply.thinking} readonly />{/if}
	</div>
{:else}
	<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
	<form
		class="card open dx-pane"
		aria-label="Question from the agent"
		onkeydown={key}
		onsubmit={(e) => {
			e.preventDefault();
			submit();
		}}
	>
		<div class="head">
			<p class="dx-label">{typing ? HEAD.text : HEAD[widget.kind]}</p>
			{#if likeable}<LikeThisMenu pick={like} busy={making} />{/if}
		</div>
		{#if likeError}<p class="dx-hint">{likeError}</p>{/if}
		<div class="prompt"><Markdown text={widget.prompt} /></div>
		{#if typing}
			<TypedChoice choices={widget.choices} bind:value={typed} disabled={!!busy} autofocus={false} onenter={submit} />
		{:else if picks}
			<ChoiceList choices={widget.choices} bind:marks disabled={!!busy} />
		{:else}
			<textarea class="dx-textarea" bind:value={typed} use:codeTyping={code} rows={widget.kind === 'explainBack' ? 4 : 2} placeholder={HOLDER[widget.kind]} aria-label={HEAD[widget.kind]}></textarea>
		{/if}
		{#if needsSure}<SureRail bind:value={sure} disabled={!!busy} />{/if}
		{#if widget.askThinking}<Thinking bind:value={thinking} />{/if}
		{#if error}
			<div class="dx-error" role="alert"><span>Didn’t send: {error}</span><button type="submit" class="dx-link">Try again</button></div>
		{/if}
		<div class="actions">
			<span class="dx-hint">{hint}</span>
			<span class="buttons">
				<Button variant="quiet" onclick={stuck} busy={busy === 'stuck'} disabled={busy === 'answer'}>
					{#snippet icon()}<LifeBuoy aria-hidden="true" />{/snippet}
					{RUNG[rung].button}
				</Button>
				<Button variant="secondary" type="submit" disabled={!ready || busy === 'stuck'} busy={busy === 'answer'}>Check</Button>
			</span>
		</div>
		{#if tellChat}<JustTellMe chatId={tellChat} disabled={!!busy} />{/if}
	</form>
{/if}

<style>
	/* one track that never grows past the dock: an auto track would size to the widest unbreakable child (a long
	   line of code), pushing the choices and the Check button off the edge */
	.card {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 14px;
		padding: 14px;
		margin-block: 6px;
	}
	.open {
		border-color: color-mix(in oklch, var(--dx-accent) 45%, var(--dx-line-2));
	}
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 10px;
	}
	.head .dx-label {
		margin: 0;
	}
	.answered {
		background: var(--dx-sunk);
	}
	.prompt {
		font-size: 14.5px;
	}
	.verdict {
		display: flex;
		align-items: center;
		gap: 6px;
		margin: 0;
		font-family: var(--dx-mono);
		font-size: 12px;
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
	.flagline {
		display: flex;
		align-items: center;
		gap: 6px;
		margin: 0;
		font-family: var(--dx-mono);
		font-size: 12px;
		color: var(--dx-wrong-ink);
	}
	.why {
		padding: 8px 10px;
		border-inline-start: 1px solid var(--dx-line-3);
		font-size: 14px;
		color: var(--dx-ink-2);
	}
	.given {
		padding: 8px 10px;
		border: 1px solid var(--dx-line);
		border-radius: var(--dx-r);
		background: var(--dx-pane-solid);
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 10px;
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: 6px;
		margin-inline-start: auto;
	}
	.asked {
		display: flex;
		align-items: center;
		gap: 8px;
		margin: 0;
		font-size: 13.5px;
		color: var(--dx-ink-2);
	}
	.asked :global(svg) {
		color: var(--dx-accent-ink);
	}
</style>
