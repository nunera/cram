<script lang="ts">
	import X from '@lucide/svelte/icons/x';
	import Check from '@lucide/svelte/icons/check';
	import Minus from '@lucide/svelte/icons/minus';
	import Timer from '@lucide/svelte/icons/timer';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Button from '#lib/dx/Button.svelte';
	import DitherFill from '#lib/dx/DitherFill.svelte';
	import DotField from '#lib/dx/DotField.svelte';
	import Loader from '#lib/dx/Loader.svelte';
	import Meter from '#lib/dx/Meter.svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import { ink } from '#lib/dx/theme.svelte.ts';
	import Markdown from '#lib/components/Markdown.svelte';
	import SureSlider from '#lib/components/study/SureSlider.svelte';
	import { api } from '#lib/api/client.ts';
	import { live, message } from '#lib/api/events.svelte.ts';
	import type { Answer, AnswerPass, Question } from '#lib/api/bindings.ts';
	import { quizKindLabel } from '#lib/model.ts';
	import { minutes, pct } from '#lib/format.ts';
	import { ui } from '#lib/ui.svelte.ts';

	/**
	 * Take a quiz, one multiple-choice question per page, then read the results. With feedback after each question,
	 * clicking a choice (or pressing its number) is the answer: right or not quite shows at once with the right
	 * choice marked and why, plus an optional "how sure were you?" and Next (Enter), which never waits on it. Under
	 * the choices, "Not sure" (N) and "I don't know" (0) answer it as wrong without a pick, like Find what you know;
	 * their feedback skips how sure (they already said). With feedback at the end, a click picks and Next (Enter)
	 * saves it and moves on. Older quizzes with typed questions are turned into multiple choice by the server before
	 * they're shown (status `rewriting`).
	 */
	const courseId = $derived(page.params.id ?? '');
	const qid = $derived(page.params.qid ?? '');
	const store = $derived(live.course(courseId));
	const g = $derived(store.graph.value!);
	const res = $derived(store.quizOf(qid));
	const quiz = $derived(res.value);
	const cfg = $derived(quiz?.config);

	let idx = $state(0);
	let picked = $state<number | null>(null);
	/** The pass being (or last) sent, so Try again repeats it. */
	let passed = $state<AnswerPass | null>(null);
	let sure = $state<number | null>(null);
	/** Anything the learner adds on the feedback; the tutor reads it with their mistakes. */
	let note = $state('');
	let shownAt = Date.now();
	let busy = $state(false);
	let error = $state<string | null>(null);
	let feedbackFor = $state<string | null>(null);
	let now = $state(Date.now());

	const answers = $derived(new Map((quiz?.answers ?? []).map((a) => [a.questionId, a])));
	const q = $derived(quiz?.questions[idx] as Question | undefined);
	/** Single-pick questions; anything else left unanswered is still being turned into multiple choice. */
	const isChoice = $derived(q?.kind === 'mcq' || q?.kind === 'trueFalse');
	const immediate = $derived(cfg?.feedback === 'immediate');
	/** How sure is asked on the feedback after each answer, so only when feedback comes per question. */
	const askSure = $derived(!!cfg?.askConfidence && immediate);
	const feedback = $derived(feedbackFor ? answers.get(feedbackFor) : undefined);
	/** How sure is asked on a picked answer's feedback; "Not sure" and "I don't know" already say it. */
	const asking = $derived(askSure && !!feedback && !feedback.pass);
	/** The next unanswered question after this one (an older quiz can have answered ones ahead), or -1. */
	const ahead = $derived((quiz?.questions ?? []).findIndex((x, i) => i > idx && !answers.has(x.id)));
	const last = $derived(ahead < 0);
	/** Unanswered questions that aren't multiple choice: what the server is rewriting. */
	const toRewrite = $derived((quiz?.questions ?? []).filter((x) => x.kind !== 'mcq' && !answers.has(x.id)).length);

	// resume at the first unanswered question; with every one answered (left before "See results"), past the last,
	// where the page offers to finish instead of starting over at question 1
	$effect(() => {
		if (quiz?.status === 'inProgress' && feedbackFor === null) {
			const first = quiz.questions.findIndex((x) => !quiz.answers.some((a) => a.questionId === x.id));
			const at = first >= 0 ? first : quiz.questions.length;
			if (at !== idx) {
				idx = at;
				clear();
			}
		}
	});

	// the clock, when the quiz has a limit
	const endsAt = $derived(cfg?.timeLimitMin && quiz?.startedAt ? quiz.startedAt + cfg.timeLimitMin * 60_000 : null);
	const left = $derived(endsAt === null ? null : Math.max(0, endsAt - now));
	$effect(() => {
		if (endsAt === null || quiz?.status !== 'inProgress') return;
		const t = setInterval(() => (now = Date.now()), 1000);
		return () => clearInterval(t);
	});
	$effect(() => {
		if (left === 0 && quiz?.status === 'inProgress' && !busy) void finish();
	});

	function clear() {
		picked = null;
		passed = null;
		sure = null;
		note = '';
		error = null;
		shownAt = Date.now();
	}

	async function start() {
		busy = true;
		error = null;
		try {
			const s = await api.startQuiz(qid);
			store.upsertQuiz(s);
			idx = 0;
			clear();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	/** A click or number key on choice `i`: the answer itself with feedback per question, else the pick Next saves. */
	function choose(i: number) {
		if (!q || !isChoice || feedbackFor || busy || i < 0 || i >= q.choices.length) return;
		picked = i;
		if (immediate) void submit(i);
	}

	/** "Not sure" / "I don't know": answered as wrong at once, in either feedback mode. */
	function pass(p: AnswerPass) {
		if (!q || !isChoice || feedbackFor || busy) return;
		picked = null;
		void submit(null, p);
	}

	/**
	 * Saves choice `i` (or a pass) for the question on screen. The question and index are taken here, not read back
	 * from state after the request: what is stored is exactly the choice that was clicked.
	 */
	async function submit(i: number | null, p: AnswerPass | null = null) {
		const question = q;
		if (!question || !quiz || busy) return;
		busy = true;
		error = null;
		passed = p;
		try {
			const a = await api.answer(qid, {
				questionId: question.id,
				response: i === null ? '' : String(i),
				elapsedMs: Math.min(4_000_000_000, Date.now() - shownAt),
				pass: p
			});
			const list = res.value?.answers;
			if (list) {
				const at = list.findIndex((x) => x.questionId === a.questionId);
				if (at >= 0) list[at] = a;
				else list.push(a);
			}
			if (immediate) feedbackFor = question.id;
			else advance();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	/**
	 * Next: on from the feedback, or (feedback at the end) save the pick and go on. How sure is already saved as
	 * it's set; a comment is saved here, and only a failed save of it keeps the learner on the question.
	 */
	async function next() {
		if (!quiz || !q || busy) return;
		if (!feedbackFor) {
			if (picked !== null) void submit(picked);
			return;
		}
		if (note.trim()) {
			busy = true;
			error = null;
			try {
				await api.reflectAnswer(qid, { questionId: feedbackFor, sure: askSure ? sure : null, note: note.trim() });
			} catch (e) {
				error = message(e);
				return;
			} finally {
				busy = false;
			}
		}
		advance();
	}

	function advance() {
		if (!quiz) return;
		feedbackFor = null;
		if (ahead < 0) void finish();
		else {
			idx = ahead;
			clear();
		}
	}

	/** How sure, said on the feedback: optional, saved as it's set, never in the way of Next. */
	function rate(n: number) {
		sure = n;
		const id = feedbackFor;
		if (!id) return;
		api.reflectAnswer(qid, { questionId: id, sure: n, note: note.trim() }).catch((e) => ui.say(`Couldn’t save how sure you were: ${message(e)}`));
	}

	async function finish() {
		busy = true;
		error = null;
		try {
			const f = await api.finishQuiz(qid);
			store.upsertQuiz(f);
			void store.graph.load();
		} catch (e) {
			error = message(e);
		} finally {
			busy = false;
		}
	}

	function key(e: KeyboardEvent) {
		if (quiz?.status !== 'inProgress' || !q) return;
		const t = e.target as HTMLElement;
		const typing = /^(TEXTAREA|INPUT|SELECT)$/.test(t.tagName) || t.isContentEditable;
		// Ctrl/Cmd Enter in the comment box goes on, like Next
		if (typing && feedbackFor && e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
			e.preventDefault();
			void next();
			return;
		}
		if (typing || e.ctrlKey || e.altKey || e.metaKey) return;
		if (e.key === 'Enter') {
			// Enter on a focused choice or pass clicks it, like any button.
			if (!feedbackFor && t.closest('.choices, .passes')) return;
			e.preventDefault();
			void next();
			return;
		}
		if (!feedbackFor && isChoice && (e.key === 'n' || e.key === 'N')) {
			e.preventDefault();
			pass('notSure');
			return;
		}
		if (!/^[0-9]$/.test(e.key)) return;
		// The same digits mean "how sure" on the feedback and "this choice" before it, never both at once.
		if (feedbackFor) {
			if (!asking) return;
			e.preventDefault();
			rate(e.key === '0' ? 10 : Number(e.key));
			return;
		}
		const n = Number(e.key);
		if (isChoice && n === 0) {
			e.preventDefault();
			pass('dontKnow');
		} else if (isChoice && n >= 1 && n <= Math.min(9, q.choices.length)) {
			e.preventDefault();
			choose(n - 1);
		}
	}

	const show = (qq: Question, r: string) => {
		if (qq.kind === 'mcq' || qq.kind === 'trueFalse') return qq.choices[Number(r)] ?? r;
		if (qq.kind === 'multiSelect')
			return r
				.split(',')
				.filter(Boolean)
				.map((i) => qq.choices[Number(i)] ?? i)
				.join('; ');
		return r;
	};
	const verdict = (a: Answer | undefined) =>
		!a
			? 'Skipped'
			: a.pass === 'notSure'
				? 'Not sure'
				: a.pass === 'dontKnow'
					? 'Didn’t know'
					: a.score === null
						? 'Being graded'
						: a.score >= 1
							? 'Right'
							: a.score > 0
								? 'Partly right'
								: 'Not quite';

	// ── results ──
	const pending = $derived(quiz?.answers.filter((a) => a.gradedBy === 'pending').length ?? 0);
	const objectives = $derived.by(() => {
		const m = new Map<string, { sum: number; n: number; graded: number }>();
		for (const qq of quiz?.questions ?? []) {
			const a = answers.get(qq.id);
			const o = m.get(qq.objective) ?? { sum: 0, n: 0, graded: 0 };
			o.n++;
			if (a?.score !== null && a?.score !== undefined) {
				o.sum += a.score;
				o.graded++;
			} else if (!a) o.graded++;
			m.set(qq.objective, o);
		}
		return [...m.entries()].map(([objective, o]) => ({ objective, score: o.graded ? o.sum / o.graded : null, n: o.n }));
	});
	const unlocked = $derived.by(() => {
		if (!quiz?.passed || !(quiz.config.kind === 'checkpoint' || quiz.config.kind === 'placement')) return [];
		const scope = new Set(quiz.config.unitIds);
		const kids = [...new Set(g.prereqs.filter((p) => scope.has(p.from)).map((p) => p.to))];
		return kids.filter((id) => {
			const s = g.states.find((x) => x.unitId === id);
			return s && s.status !== 'locked' && !s.blockedBy.length;
		});
	});
	const misses = $derived((quiz?.questions ?? []).filter((qq) => {
		const a = answers.get(qq.id);
		return !a || (a.score !== null && a.score < 1);
	}));
	/** Misses they were sure about: the server already made each a card that comes back within a day. */
	const sureMisses = $derived(misses.filter((qq) => answers.get(qq.id)?.confidence === 'sure'));
	const toCard = $derived(misses.filter((qq) => !sureMisses.includes(qq)));
	let carding = $state(false);
	let carded = $state(false);
	async function makeCards() {
		carding = true;
		try {
			for (const qq of toCard)
				await api.createCard({
					unitId: qq.unitId,
					kind: qq.kind === 'explain' || qq.kind === 'problem' ? (qq.kind === 'problem' ? 'problem' : 'explain') : 'basic',
					front: qq.prompt,
					back: show(qq, qq.answer),
					explanation: qq.explanation,
					hint: '',
					sourceLocator: ''
				});
			carded = true;
			ui.say(`${toCard.length === 1 ? 'One card' : `${toCard.length} cards`} added. They come up in your next review.`);
		} catch (e) {
			ui.say(`Couldn’t make all the cards: ${message(e)}`, { label: 'Retry', run: () => void makeCards() });
		} finally {
			carding = false;
		}
	}
	let retaking = $state(false);
	async function retake() {
		if (!quiz) return;
		retaking = true;
		try {
			const n = await api.createQuiz(courseId, $state.snapshot(quiz.config));
			store.upsertQuiz(n);
			await goto(`/c/${courseId}/quiz/${n.id}`);
		} catch (e) {
			ui.say(`Couldn’t start a new one: ${message(e)}`);
		} finally {
			retaking = false;
		}
	}
	const title = (id: string) => g.units.find((u) => u.id === id)?.title ?? 'a unit';
	const clock = (ms: number) => `${Math.floor(ms / 60000)}:${String(Math.floor((ms % 60000) / 1000)).padStart(2, '0')}`;
</script>

<svelte:window onkeydown={key} />
<svelte:head><title>{quiz?.title ?? 'Quiz'} · CRAM</title></svelte:head>

<div class="focus">
	<div class="progress" aria-hidden="true">
		{#if quiz && quiz.status === 'inProgress'}
			<div class="bar" style:inline-size={`${(answers.size / Math.max(1, quiz.questions.length)) * 100}%`}><DitherFill ramp="right" from={0.3} to={1} cell={2} colors={ink.sweep} /></div>
		{/if}
	</div>
	<header class="top">
		<a class="dx-icon" href={`/c/${courseId}/quizzes`} aria-label="Leave the quiz" title="Leave"><X /></a>
		<span class="dx-label">{quiz ? `${quizKindLabel(quiz.config.kind)} · ${quiz.title}` : 'Quiz'}</span>
		<span class="grow"></span>
		{#if left !== null && quiz?.status === 'inProgress'}
			<span class="timer num" class:low={left < 60_000} role="timer" aria-label="Time left"><Timer size={13} aria-hidden="true" /> {clock(left)}</span>
		{/if}
	</header>

	<main class="stage">
		{#if res.error && !quiz}
			<div class="dx-error" role="alert"><span>Couldn’t open the quiz: {res.error}</span><button type="button" class="dx-link" onclick={() => res.load()}>Try again</button></div>
		{:else if !quiz || !cfg}
			<Loader kind="breathe" size={22} label="Opening the quiz" />
		{:else if quiz.status === 'writing'}
			<section class="intro">
				<div class="band" aria-hidden="true"><DotField energy={0.8} /></div>
				<p class="writing"><Loader kind="spiral" size={18} label="Writing" /> <span>Writing {cfg.count} questions{cfg.unitIds.length ? ` on ${cfg.unitIds.map(title).join(', ')}` : ''}…</span></p>
				<p class="dx-hint">This usually takes under a minute. It opens here by itself.</p>
			</section>
		{:else if quiz.status === 'failed'}
			<section class="intro">
				<h1 class="dx-title">This quiz couldn’t be written</h1>
				<p class="dx-soft">{quiz.error || 'The question writer stopped without an answer.'}</p>
				<div class="row"><Button variant="secondary" busy={retaking} onclick={retake}>Try again</Button><a href={`/c/${courseId}/quizzes`}>Back to quizzes</a></div>
			</section>
		{:else if quiz.status === 'rewriting' || (quiz.status === 'inProgress' && q && !isChoice && !feedback)}
			<section class="intro">
				<div class="band" aria-hidden="true"><DotField energy={0.8} /></div>
				<p class="writing"><Loader kind="spiral" size={18} label="Rewriting" /> <span>Turning {toRewrite === 1 ? 'one question' : `${toRewrite || 'the'} questions`} into multiple choice…</span></p>
				<p class="dx-hint">This quiz was written with typed answers. Your answers so far stay as they are; it opens here by itself.</p>
			</section>
		{:else if quiz.status === 'ready'}
			<section class="intro dx-pane pane">
				<h1 class="dx-title">{quiz.title}</h1>
				<ul class="facts">
					<li><strong class="num">{quiz.questions.length}</strong> questions</li>
					<li>{cfg.timeLimitMin ? `${minutes(cfg.timeLimitMin)} on the clock` : 'No time limit'}</li>
					<li>Pass mark <strong class="num">{pct(cfg.passMark)}</strong></li>
					<li>{cfg.feedback === 'immediate' ? 'Feedback after each question' : 'Feedback at the end, like the exam'}</li>
					{#if askSure}<li>After each answer, you’ll say how sure you were</li>{/if}
				</ul>
				{#if quiz.config.kind === 'checkpoint'}<p class="dx-hint">Passing masters {cfg.unitIds.map(title).join(', ')} and unlocks what builds on it.</p>{/if}
				{#if error}<div class="dx-error" role="alert"><span>{error}</span></div>{/if}
				<div class="row"><Button variant="primary" size="lg" busy={busy} onclick={start}>Start</Button></div>
			</section>
		{:else if quiz.status === 'inProgress' && q}
			{#key q.id}
				<article class="question dx-pane" in:dissolve={{ duration: 200 }}>
					<p class="dx-label">Question {idx + 1} of {quiz.questions.length}</p>
					<div class="prompt"><Markdown text={q.prompt} /></div>

					<div class="choices" role="radiogroup" aria-label="Pick one">
						{#each q.choices as c, i (i)}
							{@const mine = feedback ? !feedback.pass && feedback.response === String(i) : picked === i}
							{@const right = !!feedback && q.answer.trim() === String(i)}
							<button
								type="button"
								role="radio"
								aria-checked={mine}
								class:on={mine}
								class:right
								class:wrong={!!feedback && mine && !right}
								disabled={!!feedback || busy}
								onclick={() => choose(i)}
							>
								<!-- on the feedback the digits say how sure, so the choices stop showing them -->
								<kbd class:gone={!!feedback}>{i + 1}</kbd>
								<span class="text"><Markdown text={c} inline /></span>
								{#if feedback && (right || mine)}
									<span class="tag">
										{#if right}<Check size={14} aria-hidden="true" />{:else}<Minus size={14} aria-hidden="true" />{/if}
										{right && mine ? 'Your answer, right' : right ? 'Right answer' : 'Your answer'}
									</span>
								{/if}
							</button>
						{/each}
					</div>

					{#if isChoice && !feedback}
						<div class="passes">
							<button type="button" disabled={busy} onclick={() => pass('notSure')}><kbd>N</kbd><span>Not sure</span></button>
							<button type="button" disabled={busy} onclick={() => pass('dontKnow')}><kbd>0</kbd><span>I don’t know</span></button>
						</div>
					{/if}

					{#if feedback}
						{@const a = feedback}
						<div class="feedback" in:dissolve={{ duration: 200 }}>
							<p class="verdict" class:good={(a.score ?? 0) >= 1} class:bad={a.score !== null && a.score < 1} role="status">
								{#if a.score === null}<Loader kind="pulse" size={14} label="Being graded" />{:else if a.score >= 1}<Check size={16} aria-hidden="true" />{:else}<Minus size={16} aria-hidden="true" />{/if}
								<strong>{verdict(a)}</strong>
							</p>
							{#if q.explanation}<div class="answer"><span class="dx-label">Why</span><Markdown text={q.explanation} /></div>{/if}
							{#if asking}<SureSlider bind:value={sure} label="How sure were you? (optional)" keys onchange={rate} />{/if}
							{#if asking && sure !== null && sure >= 7 && a.score !== null && a.score < 1}<p class="dx-hint">You were sure about this one; it comes back soon.</p>{/if}
							<label class="dx-field">
								<span class="dx-label">Anything to add? <span class="dx-faint">(optional)</span></span>
								<textarea class="dx-textarea" bind:value={note} rows="2" maxlength="2000" placeholder="What tripped you up, a question for the tutor, or why you think you were right"></textarea>
							</label>
						</div>
					{/if}

					{#if error}<div class="dx-error" role="alert"><span>{error}</span><button type="button" class="dx-link" onclick={() => (feedbackFor ? advance() : passed ? pass(passed) : picked !== null && submit(picked))}>Try again</button></div>{/if}

					<footer class="row end next">
						{#if feedback}
							<span></span>
							<Button variant="primary" busy={busy} onclick={next}>{last ? 'See results' : 'Next'} <kbd class="k">enter</kbd></Button>
						{:else if immediate}
							<span class="dx-hint">{#if busy}Checking…{:else}Pick an answer<span class="keyhint">, or press 1–{Math.min(9, q.choices.length)}</span>.{/if}</span>
						{:else}
							<span class="dx-hint">Pick one, then go on. Feedback comes at the end.</span>
							<Button variant="primary" disabled={picked === null} busy={busy} onclick={next}>{last ? 'Finish' : 'Next'} <kbd class="k">enter</kbd></Button>
						{/if}
					</footer>
				</article>
			{/key}
		{:else if quiz.status === 'inProgress'}
			<section class="intro">
				<p class="dx-soft">Every question is answered.</p>
				<Button variant="primary" busy={busy} onclick={finish}>See results</Button>
			</section>
		{:else}
			<section class="results" in:dissolve={{ duration: 260 }}>
				<header class="score dx-pane">
					<div class="big">
						<span class="dx-figure num">{quiz.score === null ? '—' : pct(quiz.score)}</span>
						<span class="dx-label">pass mark {pct(cfg.passMark)}</span>
					</div>
					<Meter value={quiz.score ?? 0} mark={cfg.passMark} height={10} label={`Score ${quiz.score === null ? 'pending' : pct(quiz.score)} against a pass mark of ${pct(cfg.passMark)}`} />
					<div class="outcome">
						{#if pending}
							<p><Loader kind="spiral" size={14} label="Grading" /> {pending === 1 ? 'One written answer is' : `${pending} written answers are`} still being graded. The score settles when they’re done.</p>
						{:else if quiz.passed && (cfg.kind === 'checkpoint' || cfg.kind === 'placement')}
							<p class="passed"><strong>Passed.</strong> {cfg.unitIds.map(title).join(', ')} {cfg.kind === 'placement' ? 'is tested out' : 'is mastered'}.</p>
							{#each unlocked as id (id)}<p class="unlock">{title(id)} is unlocked.</p>{/each}
						{:else if quiz.passed === false && (cfg.kind === 'checkpoint' || cfg.kind === 'placement')}
							<p><strong>Not yet.</strong> The misses below are what to look at; retake it when they make sense.</p>
						{:else}
							<p>{quiz.score !== null && quiz.score >= cfg.passMark ? 'Above the pass mark.' : 'Below the pass mark this time. The misses below show where.'}</p>
						{/if}
					</div>
					<div class="row">
						{#if toCard.length}<Button variant="secondary" busy={carding} disabled={carded} onclick={makeCards}>{carded ? 'Cards made' : sureMisses.length ? 'Make cards from my other misses' : 'Make cards from my misses'}</Button>{/if}
						<Button variant="quiet" busy={retaking} disabled={live.agent.value?.available === false} onclick={retake}>Retake</Button>
						<a class="back" href={`/c/${courseId}`}>Back to the map</a>
					</div>
					{#if sureMisses.length}<p class="dx-hint">{sureMisses.length === 1 ? 'The one you were sure about is already a card' : `The ${sureMisses.length} you were sure about are already cards`}; {sureMisses.length === 1 ? 'it comes' : 'they come'} back in your next review.</p>{/if}
				</header>

				{#if objectives.length > 1}
					<section class="objs dx-pane">
						<h2 class="dx-label">By objective</h2>
						{#each objectives as o (o.objective)}
							<div class="obj">
								<span class="otext"><Markdown text={o.objective} inline /></span>
								<Meter value={o.score ?? 0} label={`${o.objective}: ${o.score === null ? 'grading' : pct(o.score)}`} />
								<span class="dx-label num">{o.score === null ? '…' : pct(o.score)}</span>
							</div>
						{/each}
					</section>
				{/if}

				<ol class="review">
					{#each quiz.questions as qq, i (qq.id)}
						{@const a = answers.get(qq.id)}
						<li class="dx-pane" class:good={(a?.score ?? 0) >= 1} class:bad={!!a && a.score !== null && a.score < 1}>
							<p class="dx-label">
								{i + 1} · {verdict(a)}{a?.confidence ? ` · you were ${a.confidence === 'sure' ? 'sure' : a.confidence === 'unsure' ? 'unsure' : 'guessing'}` : ''}
								{#if a?.gradedBy === 'pending'}<Loader kind="pulse" size={11} label="Being graded" />{/if}
							</p>
							<div class="prompt small"><Markdown text={qq.prompt} /></div>
							<div class="pair">
								<div><span class="dx-label">You</span><Markdown text={!a ? '—' : a.pass ? verdict(a) : show(qq, a.response) || '—'} /></div>
								<div><span class="dx-label">Answer</span><Markdown text={show(qq, qq.answer)} /></div>
							</div>
							{#if a?.feedback}<div class="note"><span class="dx-label">Feedback</span><Markdown text={a.feedback} /></div>{/if}
							{#if qq.explanation}<div class="note"><span class="dx-label">Why</span><Markdown text={qq.explanation} /></div>{/if}
							{#if a?.note}<div class="note"><span class="dx-label">You added</span><p class="added">{a.note}</p></div>{/if}
						</li>
					{/each}
				</ol>
			</section>
		{/if}
	</main>
</div>

<style>
	.focus {
		min-block-size: 100dvh;
		display: grid;
		grid-template-rows: auto auto 1fr;
	}
	.progress {
		position: relative;
		block-size: 4px;
		background: var(--dx-line);
	}
	.bar {
		position: absolute;
		inset-block: 0;
		inset-inline-start: 0;
		transition: inline-size 300ms var(--dx-ease);
	}
	.top {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 8px 12px;
		min-inline-size: 0;
	}
	.top .dx-label {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.grow {
		flex: 1;
	}
	.timer {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		color: var(--dx-ink-2);
	}
	.timer.low {
		color: var(--dx-a2);
	}
	.stage {
		display: grid;
		justify-items: center;
		align-content: start;
		gap: 16px;
		padding: 5vh 16px 64px;
	}
	.intro {
		inline-size: min(620px, 100%);
		display: grid;
		gap: 14px;
		justify-items: start;
	}
	.pane {
		padding: 26px 28px;
	}
	.band {
		position: relative;
		inline-size: 100%;
		block-size: 80px;
	}
	.writing {
		display: flex;
		align-items: center;
		gap: 10px;
		font-size: 16px;
	}
	.facts {
		margin: 0;
		padding: 0;
		list-style: none;
		display: grid;
		gap: 4px;
		color: var(--dx-ink-2);
	}
	.facts strong {
		color: var(--dx-ink);
		font-weight: 600;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 12px;
	}
	.end {
		justify-content: space-between;
	}
	.question {
		inline-size: min(700px, 100%);
		display: grid;
		gap: 18px;
		padding: 26px 28px;
		background: var(--dx-pane-solid);
	}
	.prompt {
		font-size: 19px;
		line-height: 1.45;
		color: var(--dx-ink);
	}
	.prompt.small {
		font-size: 15px;
	}
	.choices {
		display: grid;
		gap: 6px;
	}
	.choices button {
		display: flex;
		align-items: center;
		gap: 12px;
		min-block-size: 46px;
		padding: 8px 12px;
		border: 1px solid var(--dx-line-2);
		background: var(--dx-sunk);
		text-align: start;
		font-size: 15px;
		cursor: pointer;
	}
	.choices button:hover:not(:disabled) {
		border-color: var(--dx-line-3);
	}
	.choices button.on {
		border-color: var(--dx-ink);
		background: color-mix(in oklch, var(--dx-ink) 8%, var(--dx-sunk));
	}
	/* right is purple, wrong is orange, wherever an answer is marked */
	.choices button.right {
		border-color: oklch(0.68 0.19 300);
		background: color-mix(in oklch, oklch(0.68 0.19 300) 16%, var(--dx-sunk));
	}
	.choices button.wrong {
		border-color: oklch(0.74 0.16 55);
		background: color-mix(in oklch, oklch(0.74 0.16 55) 12%, var(--dx-sunk));
	}
	.choices button:disabled {
		cursor: default;
	}
	.choices .text {
		flex: 1;
		min-inline-size: 0;
	}
	.choices kbd.gone {
		visibility: hidden;
	}
	/* "Not sure" and "I don't know": side by side, the same size, as in Find what you know */
	.passes {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 8px;
	}
	.passes button {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 10px;
		min-inline-size: 0;
		min-block-size: 44px;
		padding: 8px 14px;
		border: 1px solid var(--dx-line-2);
		border-radius: 999px;
		background: var(--dx-pane-solid);
		font: 500 15px / 1.25 var(--dx-sans);
		color: var(--dx-ink);
		cursor: pointer;
	}
	.passes button:hover:not(:disabled) {
		border-color: var(--dx-ink-3);
	}
	.passes button:disabled {
		opacity: 0.55;
		cursor: default;
	}
	@media (pointer: coarse) {
		.keyhint {
			display: none;
		}
	}
	.tag {
		flex: none;
		display: inline-flex;
		align-items: center;
		gap: 4px;
		font: 600 12px / 1 var(--dx-sans);
		color: var(--dx-ink);
	}
	.right .tag {
		color: oklch(0.78 0.15 300);
	}
	.wrong .tag {
		color: oklch(0.78 0.15 55);
	}
	/* Next stays on screen however long the why runs */
	.next {
		position: sticky;
		inset-block-end: 0;
		z-index: 1;
		margin-inline: -28px;
		margin-block-end: -26px;
		padding: 12px 28px;
		background: var(--dx-pane-solid);
		border-block-start: 1px solid var(--dx-line);
	}
	.big {
		font-size: 18px;
		min-block-size: 46px;
	}
	.feedback {
		display: grid;
		gap: 12px;
		padding-block-start: 16px;
		border-block-start: 1px solid var(--dx-line-2);
	}
	.verdict {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px;
		font-size: 15px;
	}
	.verdict.good {
		color: oklch(0.78 0.15 300);
	}
	.verdict.bad {
		color: oklch(0.78 0.15 55);
	}
	.answer,
	.note {
		display: grid;
		gap: 3px;
		font-size: 14.5px;
		color: var(--dx-ink-2);
	}
	.k {
		margin-inline-start: 4px;
		color: inherit;
		border-color: currentColor;
		opacity: 0.6;
	}
	.results {
		inline-size: min(760px, 100%);
		display: grid;
		gap: 12px;
	}
	.score {
		display: grid;
		gap: 14px;
		padding: 22px 24px;
	}
	.score .big {
		display: flex;
		align-items: baseline;
		gap: 14px;
	}
	.score .big .dx-figure {
		font-size: 56px;
		line-height: 1;
	}
	.outcome {
		display: grid;
		gap: 4px;
		font-size: 15px;
		color: var(--dx-ink-2);
	}
	.outcome p {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px;
	}
	.outcome strong {
		color: var(--dx-ink);
	}
	.passed strong {
		color: var(--dx-accent-ink);
	}
	.unlock {
		color: var(--dx-accent-ink);
	}
	.back {
		font-family: var(--dx-sans);
		font-size: 12px;
	}
	.objs {
		display: grid;
		gap: 10px;
		padding: 16px 18px;
	}
	.obj {
		display: grid;
		grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr) 4ch;
		align-items: center;
		gap: 12px;
		font-size: 13.5px;
	}
	.review {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: 6px;
	}
	.review li {
		display: grid;
		gap: 10px;
		padding: 14px 16px;
	}
	.review li.good {
		border-color: color-mix(in oklch, oklch(0.68 0.19 300) 45%, var(--dx-line));
	}
	.review li.bad {
		border-color: color-mix(in oklch, oklch(0.74 0.16 55) 40%, var(--dx-line));
	}
	.review .dx-label {
		display: flex;
		align-items: center;
		gap: 6px;
	}
	.pair {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 12px;
		font-size: 14px;
	}
	.pair > div {
		display: grid;
		gap: 3px;
		align-content: start;
	}
	@media (max-width: 600px) {
		.stage {
			padding-block-start: 2vh;
		}
		.question,
		.pane {
			padding: 18px 16px;
		}
		.prompt {
			font-size: 17px;
		}
		.next {
			margin-inline: -16px;
			margin-block-end: -18px;
			padding: 12px 16px;
		}
		.pair,
		.obj {
			grid-template-columns: 1fr;
		}
	}
</style>
