<script lang="ts">
	import Check from '@lucide/svelte/icons/check';
	import X from '@lucide/svelte/icons/x';
	import RotateCcw from '@lucide/svelte/icons/rotate-ccw';
	import Swords from '@lucide/svelte/icons/swords';
	import Button from '#lib/dx/Button.svelte';
	import Select from '#lib/dx/Select.svelte';
	import Face from '#lib/components/account/Face.svelte';
	import Markdown from '#lib/components/Markdown.svelte';
	import ChoiceList from '#lib/components/study/ChoiceList.svelte';
	import { crossKey, crossOut, type ChoiceMarks } from '#lib/components/study/crossout.ts';
	import { api } from '#lib/api/client.ts';
	import { live, message } from '#lib/api/events.svelte.ts';
	import type { Question } from '#lib/api/bindings.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { firstName } from './clock.ts';
	import { together } from './room.svelte.ts';

	/**
	 * The quiz duel: the host picks one of a course's quizzes (its multiple-choice questions) or five of their own
	 * cards; everyone in the room gets the same five questions and answers on their own screen. Nobody sees an answer,
	 * or anyone's picks, until everyone has finished. Then: who won, both scores, a tick or a cross per question per
	 * person, Done and Rematch (five new ones). The host's server grades by choice index.
	 */
	let { courseId = '' }: { courseId?: string } = $props();

	const room = $derived(together.room);
	const duel = $derived(room?.duel ?? null);
	const hostName = $derived(firstName(room?.members.find((m) => m.host)?.name ?? 'the host'));
	// Done hides a finished duel here until the next one starts
	let dismissed = $state(0);
	const showing = $derived(duel && duel.round !== dismissed ? duel : null);

	// ── the host's choice ──
	const CARDS = '__cards__';
	let course = $state('');
	$effect(() => {
		if (!course) course = courseId || room?.courseId || '';
	});
	const store = $derived(course ? live.course(course) : null);
	$effect(() => store?.quizzes.ensure());
	const choiceable = (q: Question) => (q.kind === 'mcq' || q.kind === 'trueFalse') && /^\s*\d+\s*$/.test(q.answer) && Number(q.answer) < q.choices.length && q.choices.length >= 2;
	const quizOptions = $derived(
		(store?.quizzes.value ?? [])
			.filter((q) => q.status !== 'writing' && q.status !== 'failed')
			.map((q) => {
				const n = q.questions.filter(choiceable).length;
				return { value: q.id, label: `${q.title} · ${n} multiple choice`, disabled: n < 5 ? 'Needs 5 multiple-choice questions' : false };
			})
	);
	let source = $state(CARDS);
	let starting = $state(false);
	let startError = $state<string | null>(null);

	async function start() {
		starting = true;
		startError = null;
		try {
			together.apply(await api.startDuel({ courseId: course, quizId: source === CARDS ? null : source }));
		} catch (e) {
			startError = message(e);
		} finally {
			starting = false;
		}
	}

	// ── playing ──
	const mine = $derived(showing?.players.find((p) => p.member === room?.me));
	const at = $derived(mine ? mine.picks.findIndex((p) => p === null) : -1);
	// the question last answered, held until the room's next view moves on (an answer is final)
	let sent = $state('');
	const asked = $derived(showing ? `${showing.round}-${at}` : '');
	async function pick(choice: number) {
		if (!showing || at < 0 || sent === asked) return;
		sent = asked;
		try {
			await api.duelAnswer({ round: showing.round, index: at, choice });
		} catch (e) {
			sent = '';
			ui.say(`That answer didn’t reach the room: ${message(e)}`);
		}
	}
	/** What is crossed out on the question on screen: every question starts clean. */
	let marks = $derived.by<ChoiceMarks>(() => {
		void asked;
		return { picks: [], out: [] };
	});
	function key(e: KeyboardEvent) {
		if (!showing || at < 0 || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
		if (/^(TEXTAREA|INPUT)$/.test((e.target as HTMLElement).tagName)) return;
		const count = showing.questions[at].choices.length;
		const out = crossKey(e, count);
		const n = Number(e.key);
		if (out !== null) {
			e.preventDefault();
			marks = crossOut(marks, out);
		} else if (n >= 1 && n <= count) {
			e.preventDefault();
			void pick(n - 1);
		}
	}

	// ── results ──
	const rivals = $derived(showing?.players.filter((p) => p.member !== room?.me) ?? []);
	const headline = $derived.by(() => {
		if (!showing?.finished || !mine) return '';
		const mineScore = mine.score ?? 0;
		const best = Math.max(...rivals.map((p) => p.score ?? 0), 0);
		if (rivals.length === 1) {
			const d = mineScore - best;
			return d > 0 ? `You won by ${d}` : d < 0 ? `${firstName(rivals[0].name)} won by ${-d}` : 'A tie';
		}
		const top = showing.players.filter((p) => (p.score ?? 0) === Math.max(mineScore, best));
		return top.length > 1 ? 'A tie at the top' : top[0].member === mine.member ? 'You won' : `${firstName(top[0].name)} won`;
	});
	const sides = $derived(showing ? [...(mine ? [mine] : []), ...rivals] : []);
	let rematching = $state(false);
	async function rematch() {
		rematching = true;
		try {
			together.apply(await api.rematch());
		} catch (e) {
			ui.say(`Couldn’t start a rematch: ${message(e)}`);
		} finally {
			rematching = false;
		}
	}
</script>

<svelte:window onkeydown={key} />

{#if room}
	<section class="duel dx-pane" aria-label="Quiz duel">
		{#if !showing}
			{#if together.host}
				<header class="head">
					<span class="dx-label">Quiz duel</span>
					<h2 class="dx-title">The same five questions, at the same time</h2>
					<p class="dx-soft">Multiple choice only, graded here by the answer key. Nobody sees an answer until everyone is done.</p>
				</header>
				<div class="pick">
					<Select
						label="Course"
						options={(live.courses.value ?? []).map((c) => ({ value: c.id, label: c.title }))}
						bind:value={course}
						onchange={() => (source = CARDS)}
					/>
					<Select label="Questions from" options={[{ value: CARDS, label: 'Five from my cards' }, ...quizOptions]} bind:value={source} />
				</div>
				{#if startError}<p class="dx-error" role="alert">{startError}</p>{/if}
				<div class="foot">
					<Button variant="primary" size="lg" busy={starting} disabled={!course || together.others.length === 0} onclick={start} title={together.others.length ? '' : 'Your friend needs to be in the room first'}>
						{#snippet icon()}<Swords />{/snippet}Start the duel
					</Button>
				</div>
			{:else}
				<header class="head">
					<span class="dx-label">Quiz duel</span>
					<h2 class="dx-title">Waiting for {hostName}</h2>
					<p class="dx-soft">When {hostName} starts a duel, the five questions show up here for both of you.</p>
				</header>
			{/if}
		{:else if !showing.finished}
			{@const others = showing.players.filter((p) => p.member !== room.me)}
			<header class="head">
				<span class="dx-label">Quiz duel · {showing.title} · same five questions</span>
				{#if mine && at >= 0}
					<h2 class="dx-title">Question {at + 1} of {showing.questions.length}</h2>
				{:else if mine}
					<h2 class="dx-title">Done. Waiting for {others.filter((p) => p.answered < showing.questions.length).map((p) => firstName(p.name)).join(' and ')}</h2>
				{:else}
					<h2 class="dx-title">This duel started before you joined</h2>
					<p class="dx-soft">You’re in the next one.</p>
				{/if}
			</header>
			{#if mine && at >= 0}
				{@const q = showing.questions[at]}
				{#key `${showing.round}-${at}`}
					<div class="question">
						<div class="prompt"><Markdown text={q.prompt} /></div>
						<ChoiceList choices={q.choices} bind:marks disabled={sent === asked} label="Your answer" onpick={pick} />
						<p class="dx-hint">Pick with the number keys, Shift crosses out. No going back.</p>
					</div>
				{/key}
			{/if}
			<ul class="race">
				{#each showing.players as p (p.member)}
					<li><span>{p.member === room.me ? 'You' : firstName(p.name)}</span><span class="dx-soft">{p.answered} of {showing.questions.length}</span></li>
				{/each}
			</ul>
		{:else}
			<header class="head">
				<span class="dx-label">Quiz duel · {showing.title} · same five questions</span>
				<h1 class="dx-title big" data-testid="duel-headline">{headline}</h1>
			</header>
			<div class="scores" style:--n={sides.length}>
				{#each sides as s (s.member)}
					{@const top = (s.score ?? 0) === Math.max(...sides.map((x) => x.score ?? 0))}
					<div class="side" class:won={top && sides.some((x) => (x.score ?? 0) !== (s.score ?? 0))}>
						<Face person={room.members.find((m) => m.id === s.member) ?? { name: s.name }} size={48} />
						<span class="who">{s.member === room.me ? 'You' : firstName(s.name)}</span>
						<span class="score"><span class="dx-figure">{s.score ?? 0}</span><span class="of dx-faint">/ {showing.questions.length}</span></span>
					</div>
				{/each}
			</div>
			<ol class="qs" style:--n={sides.length}>
				<li class="row head-row dx-label">
					<span></span><span>Question</span>
					{#each sides as s (s.member)}<span>{s.member === room.me ? 'You' : firstName(s.name)}</span>{/each}
				</li>
				{#each showing.questions as q, i (i)}
					<li class="row">
						<span class="n dx-faint">{i + 1}</span>
						<span class="text"><Markdown text={q.prompt} inline /></span>
						{#each sides as s (s.member)}
							{@const ok = s.marks[i]}
							<span class="mark" class:ok aria-label={ok ? 'right' : 'wrong'}>{#if ok}<Check />{:else}<X />{/if}</span>
						{/each}
					</li>
				{/each}
			</ol>
			<footer class="foot">
				<Button variant="quiet" onclick={() => (dismissed = showing.round)}>Done</Button>
				{#if together.host}
					<Button variant="primary" size="lg" busy={rematching} onclick={rematch}>{#snippet icon()}<RotateCcw />{/snippet}Rematch</Button>
				{:else}
					<span class="dx-hint">{hostName} can start a rematch.</span>
				{/if}
			</footer>
		{/if}
	</section>
{/if}

<style>
	.duel {
		display: grid;
		align-content: start;
		gap: 22px;
		padding: clamp(18px, 3vw, 32px);
		background: var(--dx-pane-solid);
	}
	.head {
		display: grid;
		gap: 8px;
		text-align: center;
		justify-items: center;
	}
	.head p {
		margin: 0;
		max-inline-size: 52ch;
	}
	.big {
		font-size: 34px;
	}
	.pick {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 10px;
	}
	.foot {
		display: flex;
		justify-content: center;
		align-items: center;
		gap: 10px;
	}
	.question {
		display: grid;
		gap: 16px;
		max-inline-size: 720px;
		inline-size: 100%;
		justify-self: center;
	}
	.prompt {
		font-size: clamp(18px, 2vw, 24px);
		line-height: 1.35;
	}
	.race {
		display: flex;
		justify-content: center;
		gap: 22px;
		margin: 0;
		padding: 0;
		list-style: none;
		font-size: 13.5px;
	}
	.race li {
		display: inline-flex;
		gap: 8px;
	}
	.race li span:first-child {
		font-weight: 600;
	}
	.scores {
		display: grid;
		grid-template-columns: repeat(var(--n), minmax(0, 1fr));
		gap: 12px;
		max-inline-size: 640px;
		inline-size: 100%;
		justify-self: center;
	}
	.side {
		display: grid;
		justify-items: center;
		gap: 10px;
		padding: 22px 16px 18px;
		border: 1px solid var(--dx-line);
		border-radius: var(--dx-r);
		background: var(--dx-sunk);
	}
	.side.won {
		border-color: color-mix(in oklch, var(--dx-accent) 55%, transparent);
	}
	.who {
		font-weight: 600;
	}
	.score {
		display: inline-flex;
		align-items: baseline;
		gap: 6px;
	}
	.of {
		font-size: 18px;
	}
	.qs {
		margin: 0;
		padding: 0;
		list-style: none;
		max-inline-size: 640px;
		inline-size: 100%;
		justify-self: center;
	}
	.row {
		display: grid;
		grid-template-columns: 24px minmax(0, 1fr) repeat(var(--n), 64px);
		align-items: center;
		gap: 12px;
		padding: 10px 4px;
		font-size: 14.5px;
	}
	.row + .row {
		border-block-start: 1px solid var(--dx-line);
	}
	.head-row {
		padding-block: 0 8px;
	}
	.head-row span:nth-child(n + 3) {
		text-align: center;
	}
	.n {
		font-variant-numeric: tabular-nums;
	}
	.text {
		min-inline-size: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.mark {
		justify-self: center;
		display: grid;
		place-items: center;
		inline-size: 24px;
		block-size: 24px;
		border-radius: 999px;
		color: var(--dx-ink-3);
		background: var(--dx-line);
	}
	.mark.ok {
		color: var(--dx-ground);
		background: var(--dx-accent);
	}
	.mark :global(svg) {
		inline-size: 14px;
		block-size: 14px;
		stroke-width: 2.5;
	}
	@media (max-width: 640px) {
		.pick {
			grid-template-columns: 1fr;
		}
	}
</style>
