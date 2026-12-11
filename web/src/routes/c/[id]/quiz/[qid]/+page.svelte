<script lang="ts">
	import X from '@lucide/svelte/icons/x';
	import Check from '@lucide/svelte/icons/check';
	import Minus from '@lucide/svelte/icons/minus';
	import Timer from '@lucide/svelte/icons/timer';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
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
	import ChoiceList from '#lib/components/study/ChoiceList.svelte';
	import SureRail, { nudge, ZONES } from '#lib/components/study/SureRail.svelte';
	import WriterLog from '#lib/components/study/WriterLog.svelte';
	import { api } from '#lib/api/client.ts';
	import { live, message } from '#lib/api/events.svelte.ts';
	import type { Answer, AnswerPass, Question } from '#lib/api/bindings.ts';
	import { clozeHide, quizKindLabel } from '#lib/model.ts';
	import { minutes, pct } from '#lib/format.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { chooseNext, learnWithTutor } from '#lib/actions.ts';
	import GraduationCap from '@lucide/svelte/icons/graduation-cap';
	import Compass from '@lucide/svelte/icons/compass';

	/**
	 * Take a quiz, one question per page, then read the results. A choice question: click a choice or press 1–9 to
	 * pick it (it can change), set how sure on the rail when the quiz asks (← →, before anything is revealed, in both
	 * feedback modes), then Check (Enter). With feedback after each question the answer is final once checked: Right
	 * or Not quite, the right choice next to the pick, the why, an optional comment the tutor reads, and Next (Enter).
	 * With feedback at the end it is saved and the next question comes. "Not sure" (N) and "I don't know" (0) answer
	 * as wrong without a pick or a how-sure. Typed, number, fill-in, explain and problem questions (from a quiz with
	 * mixed types) take a text box and Ctrl Enter.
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
	let picks = $state<number[]>([]);
	let typed = $state('');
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
	const single = $derived(q?.kind === 'mcq' || q?.kind === 'trueFalse');
	const multi = $derived(q?.kind === 'multiSelect');
	const immediate = $derived(cfg?.feedback === 'immediate');
	const askSure = $derived(!!cfg?.askConfidence);
	const feedback = $derived(feedbackFor ? answers.get(feedbackFor) : undefined);
	/** The next unanswered question after this one (an older quiz can have answered ones ahead), or -1. */
	const ahead = $derived((quiz?.questions ?? []).findIndex((x, i) => i > idx && !answers.has(x.id)));
	const last = $derived(ahead < 0);
	const response = $derived(single ? (picked === null ? '' : String(picked)) : multi ? [...picks].sort((a, b) => a - b).join(',') : typed.trim());
	const ready = $derived(response !== '' && (!askSure || sure !== null));
	const hint = $derived.by(() => {
		if (!q) return '';
		if (response === '') return single ? `Pick one with a click or 1–${Math.min(9, q.choices.length)}` : multi ? 'Pick every one that fits' : 'Type your answer';
		if (askSure && sure === null) return 'Now set how sure you are (← →)';
		return single ? 'Enter checks' : 'Ctrl Enter checks';
	});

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

	// while the questions are written: how long it has been, and (on asking) what the writer is doing; a failed
	// quiz shows what it did last
	const progress = $derived(quiz?.status === 'writing' || quiz?.status === 'failed' ? store.progressOf(qid) : null);
	const writingFor = $derived(quiz ? Math.max(0, now - quiz.createdAt) : 0);
	let seeing = $state(false);
	$effect(() => {
		if (quiz?.status !== 'writing') return;
		now = Date.now();
		const t = setInterval(() => (now = Date.now()), 1000);
		return () => clearInterval(t);
	});
	/** Stops the writer: the quiz fails as stopped, with Try again and what the writer did. */
	let stopping = $state(false);
	async function stopWriting() {
		stopping = true;
		try {
			store.upsertQuiz(await api.stopQuiz(qid));
		} catch (e) {
			ui.say(`Couldn’t stop the writer: ${message(e)}`);
		} finally {
			stopping = false;
		}
	}

	function clear() {
		picked = null;
		picks = [];
		typed = '';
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

	function toggle(i: number) {
		picks = picks.includes(i) ? picks.filter((x) => x !== i) : [...picks, i];
	}

	/** "Not sure" / "I don't know": answered as wrong at once, in either feedback mode, with no how-sure. */
	function pass(p: AnswerPass) {
		if (!q || feedbackFor || busy) return;
		void submit(p);
	}

	/**
	 * Saves the answer on screen, with how sure. The question is taken here, not read back from state after the
	 * request: what is stored is exactly what was picked.
	 */
	async function submit(p: AnswerPass | null = null) {
		const question = q;
		if (!question || !quiz || busy || feedbackFor) return;
		if (!p && !ready) return;
		busy = true;
		error = null;
		passed = p;
		try {
			const a = await api.answer(qid, {
				questionId: question.id,
				response: p ? '' : response,
				elapsedMs: Math.min(4_000_000_000, Date.now() - shownAt),
				sure: p ? null : sure,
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

	/** Next, from the feedback: a comment is saved here, and only a failed save keeps the learner on the question. */
	async function next() {
		if (!quiz || !q || busy) return;
		if (!feedbackFor) return void submit();
		if (note.trim()) {
			busy = true;
			error = null;
			try {
				await api.reflectAnswer(qid, { questionId: feedbackFor, note: note.trim() });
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
		if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
			e.preventDefault();
			void next();
			return;
		}
		if (typing || e.ctrlKey || e.altKey || e.metaKey) return;
		if (e.key === 'Enter') {
			// Enter on a focused button clicks it, like any button; on the sure rail it goes on.
			if (t.tagName === 'BUTTON' && !t.closest('.choices')) return;
			e.preventDefault();
			void next();
			return;
		}
		if (t.getAttribute('role') === 'slider') return;
		if (feedbackFor) return;
		if (askSure && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
			e.preventDefault();
			sure = nudge(sure, e.key === 'ArrowRight' ? 1 : -1);
			return;
		}
		if (e.key === 'n' || e.key === 'N') {
			e.preventDefault();
			pass('notSure');
			return;
		}
		if (e.key === '0') {
			e.preventDefault();
			pass('dontKnow');
			return;
		}
		const n = Number(e.key);
		if ((single || multi) && n >= 1 && n <= Math.min(9, q.choices.length)) {
			e.preventDefault();
			if (single) picked = n - 1;
			else toggle(n - 1);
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
	const sureWords = (a: Answer | undefined) => {
		if (!a?.sure) return '';
		const z = ZONES.find((x) => a.sure! >= x.from && a.sure! <= x.to);
		return ` · you said ${a.sure} / 10 (${z?.label.toLowerCase()})`;
	};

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
	const misses = $derived(
		(quiz?.questions ?? []).filter((qq) => {
			const a = answers.get(qq.id);
			return !a || (a.score !== null && a.score < 1);
		})
	);
	/** Misses the server already made into cards (the ones they were sure about, once the quiz settled). */
	const carded = $derived(misses.filter((qq) => !!answers.get(qq.id)?.cardId));
	const toCard = $derived(misses.filter((qq) => !answers.get(qq.id)?.cardId));
	let carding = $state(false);
	let madeCards = $state(false);
	/** A card from a missed question: the choices on the front when it had them, the right one on the back. */
	function cardOf(qq: Question) {
		const letters = (i: number) => String.fromCharCode(65 + i);
		const choices = (qq.kind === 'mcq' || qq.kind === 'multiSelect') && qq.choices.length > 0;
		return {
			unitId: qq.unitId,
			kind: qq.kind === 'problem' ? ('problem' as const) : qq.kind === 'explain' ? ('explain' as const) : ('basic' as const),
			front: choices ? `${qq.prompt}\n\n${qq.choices.map((c, i) => `- ${letters(i)}. ${c}`).join('\n')}` : qq.prompt,
			back: choices
				? qq.answer
						.split(',')
						.map((i) => `${letters(Number(i))}. ${qq.choices[Number(i)] ?? ''}`)
						.join('; ')
				: show(qq, qq.answer),
			explanation: qq.explanation,
			hint: '',
			sourceLocator: ''
		};
	}
	async function makeCards() {
		carding = true;
		try {
			for (const qq of toCard) await api.createCard(cardOf(qq));
			madeCards = true;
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
	/** The unit this quiz missed most in: the one the tutor teaches. */
	const missUnit = $derived.by(() => {
		const n = new Map<string, number>();
		for (const qq of misses) n.set(qq.unitId, (n.get(qq.unitId) ?? 0) + 1);
		return [...n.entries()].sort((a, b) => b[1] - a[1])[0]?.[0] ?? cfg?.unitIds[0] ?? null;
	});
	let tutoring = $state(false);
	async function tutor() {
		if (!missUnit) return;
		tutoring = true;
		try {
			await learnWithTutor(store, missUnit);
		} finally {
			tutoring = false;
		}
	}
	const title = (id: string) => g.units.find((u) => u.id === id)?.title ?? 'a unit';
	const clock = (ms: number) => `${Math.floor(ms / 60000)}:${String(Math.floor((ms % 60000) / 1000)).padStart(2, '0')}`;
	const HOLDER: Partial<Record<Question['kind'], string>> = {
		numeric: 'A number',
		short: 'A word, term or expression',
		cloze: 'What goes in the blank',
		explain: 'In your own words',
		problem: 'Work it through; end with the result'
	};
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
				<p class="writing"><Loader kind="spiral" size={18} label="Writing" /> <span>{quiz.questions.length ? `Writing ${quiz.questions.length} of ${cfg.count} questions` : `Writing ${cfg.count} questions`}{cfg.unitIds.length ? ` on ${cfg.unitIds.map(title).join(', ')}` : ''}…</span></p>
				<p class="dx-hint">
					<span class="num">{clock(writingFor)}</span> so far. There’s no time limit: {cfg.count > 20
						? `a quiz this long is written in ${Math.ceil(cfg.count / 15)} parts of about 15 questions, and at high effort can take 20 minutes or more.`
						: 'a short quiz takes a minute or two, longer at high effort.'} It opens here by itself.
				</p>
				<div class="row end acts">
					<button type="button" class="dx-link see" class:open={seeing} aria-expanded={seeing} aria-controls="writer-log" onclick={() => (seeing = !seeing)}>
						<ChevronRight size={13} aria-hidden="true" />{seeing ? 'Hide progress' : 'See progress'}
					</button>
					<button type="button" class="dx-link quiet" disabled={stopping} onclick={stopWriting}>{stopping ? 'Stopping…' : 'Stop writing'}</button>
				</div>
				{#if seeing}
					<div id="writer-log" class="logwrap">
						<WriterLog lines={progress?.value ?? []} from={quiz.createdAt} empty={progress?.error ? `Couldn’t load the progress: ${progress.error}` : 'Starting the writer…'} />
					</div>
				{/if}
			</section>
		{:else if quiz.status === 'failed'}
			<section class="intro">
				<h1 class="dx-title">This quiz couldn’t be written</h1>
				<p class="dx-soft">{quiz.error || 'The question writer stopped without an answer.'}</p>
				{#if progress?.value?.length}
					<div class="logwrap">
						<span class="dx-label">What the writer did last</span>
						<WriterLog lines={progress.value} from={quiz.createdAt} label="What the writer did last" />
					</div>
				{/if}
				<div class="row"><Button variant="secondary" busy={retaking} onclick={retake}>Try again</Button><a href={`/c/${courseId}/quizzes`}>Back to quizzes</a></div>
			</section>
		{:else if quiz.status === 'ready'}
			<section class="intro dx-pane pane">
				<h1 class="dx-title">{quiz.title}</h1>
				<ul class="facts">
					<li><strong class="num">{quiz.questions.length}</strong> questions</li>
					<li>{cfg.timeLimitMin ? `${minutes(cfg.timeLimitMin)} on the clock` : 'No time limit'}</li>
					<li>Pass mark <strong class="num">{pct(cfg.passMark)}</strong></li>
					<li>{cfg.feedback === 'immediate' ? 'Feedback after each question' : 'Feedback at the end, like the exam'}</li>
					{#if askSure}<li>Before each answer is checked, you say how sure you are</li>{/if}
				</ul>
				{#if quiz.config.kind === 'checkpoint'}<p class="dx-hint">Passing masters {cfg.unitIds.map(title).join(', ')} and unlocks what builds on it.</p>{/if}
				{#if error}<div class="dx-error" role="alert"><span>{error}</span></div>{/if}
				<div class="row"><Button variant="primary" size="lg" busy={busy} onclick={start}>Start</Button></div>
			</section>
		{:else if quiz.status === 'inProgress' && q}
			{#key q.id}
				<article class="question dx-pane" in:dissolve={{ duration: 200 }}>
					<p class="dx-label">Question {idx + 1} of {quiz.questions.length}</p>
					<div class="prompt"><Markdown text={q.kind === 'cloze' ? clozeHide(q.prompt) : q.prompt} /></div>

					{#if feedback}
						{@const a = feedback}
						{#if single}
							<ChoiceList choices={q.choices} picked={a.pass ? null : Number(a.response)} right={Number(q.answer)} revealed />
						{:else if multi}
							<ChoiceList choices={q.choices} right={null} revealed />
						{:else}
							<div class="given"><span class="dx-label">You</span><Markdown text={a.pass ? verdict(a) : a.response || '—'} /></div>
						{/if}
						<div class="feedback" in:dissolve={{ duration: 200 }}>
							<p class="verdict" class:good={(a.score ?? 0) >= 1} role="status">
								{#if a.score === null}<Loader kind="pulse" size={14} label="Being graded" />{:else if a.score >= 1}<Check size={16} aria-hidden="true" />{:else}<Minus size={16} aria-hidden="true" />{/if}
								<strong>{verdict(a)}</strong>
								{#if a.sure}<span class="dx-label">· you said {a.sure} / 10</span>{/if}
							</p>
							{#if !single}<div class="answer"><span class="dx-label">Answer</span><Markdown text={show(q, q.answer)} /></div>{/if}
							{#if a.feedback}<div class="answer"><span class="dx-label">Feedback</span><Markdown text={a.feedback} /></div>{/if}
							{#if q.explanation}<div class="answer"><span class="dx-label">Why</span><Markdown text={q.explanation} /></div>{/if}
							{#if a.confidence === 'sure' && a.score !== null && a.score < 1}<p class="dx-hint">You were sure about this one, so it becomes a card that comes back soon.</p>{/if}
							<label class="dx-field">
								<span class="dx-label">Anything to add? <span class="dx-faint">(optional)</span></span>
								<textarea class="dx-textarea" bind:value={note} rows="2" maxlength="2000" placeholder="What tripped you up, a question for the tutor, or why you think you were right"></textarea>
							</label>
						</div>
					{:else}
						{#if single}
							<ChoiceList choices={q.choices} bind:picked disabled={busy} label="Pick one" />
						{:else if multi}
							<div class="choices" role="group" aria-label="Pick every one that fits">
								{#each q.choices as c, i (i)}
									<button type="button" role="checkbox" class="pick dx-dith" class:on={picks.includes(i)} aria-checked={picks.includes(i)} disabled={busy} onclick={() => toggle(i)}>
										<kbd>{i + 1}</kbd><span class="text"><Markdown text={c} inline /></span>
									</button>
								{/each}
							</div>
						{:else if q.kind === 'explain' || q.kind === 'problem'}
							<textarea class="dx-textarea typed" bind:value={typed} rows="6" placeholder={HOLDER[q.kind]} aria-label="Your answer"></textarea>
						{:else}
							<input class="dx-input typed" bind:value={typed} inputmode={q.kind === 'numeric' ? 'decimal' : 'text'} placeholder={HOLDER[q.kind]} aria-label="Your answer" />
						{/if}
						{#if askSure}<SureRail bind:value={sure} disabled={busy} />{/if}
						<div class="passes">
							<button type="button" class="dx-btn dx-dith" disabled={busy} onclick={() => pass('notSure')}><kbd>N</kbd><span>Not sure</span></button>
							<button type="button" class="dx-btn dx-dith" disabled={busy} onclick={() => pass('dontKnow')}><kbd>0</kbd><span>I don’t know</span></button>
						</div>
					{/if}

					{#if error}<div class="dx-error" role="alert"><span>{error}</span><button type="button" class="dx-link" onclick={() => (feedbackFor ? next() : passed ? pass(passed) : submit())}>Try again</button></div>{/if}

					<footer class="row end next">
						{#if feedback}
							<span></span>
							<Button variant="primary" busy={busy} onclick={next}>{last ? 'See results' : 'Next'} <kbd class="k">enter</kbd></Button>
						{:else}
							<span class="dx-hint">{busy ? 'Checking…' : hint}</span>
							<Button variant="primary" disabled={!ready} busy={busy} onclick={() => submit()}>{immediate ? 'Check' : last ? 'Finish' : 'Next'} <kbd class="k">enter</kbd></Button>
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
							<p><strong>Not yet.</strong> Learn what you missed with the tutor, then retake it.</p>
						{:else}
							<p>{quiz.score !== null && quiz.score >= cfg.passMark ? 'Above the pass mark.' : 'Below the pass mark this time. The misses below show where.'}</p>
						{/if}
					</div>
					{#if !pending}
						<div class="row">
							{#if quiz.passed === false && missUnit}
								<Button variant="primary" size="lg" busy={tutoring} disabled={live.agent.value?.available === false} onclick={tutor}>{#snippet icon()}<GraduationCap />{/snippet}Learn what you missed with the tutor</Button>
							{:else}
								<Button variant="primary" size="lg" onclick={() => void chooseNext(courseId)}>{#snippet icon()}<Compass />{/snippet}Choose what’s next</Button>
							{/if}
						</div>
					{/if}
					{#if quiz.passed === false && missUnit}<p class="dx-hint">The tutor starts from this quiz and teaches {title(missUnit)} where you missed it, then you pick what’s next.</p>{/if}
					<div class="row quiet">
						<Button variant="quiet" busy={retaking} disabled={live.agent.value?.available === false} onclick={retake}>Retake</Button>
						<a class="back" href={`/c/${courseId}`}>Back to the map</a>
						{#if toCard.length && !pending}<button type="button" class="dx-link back" disabled={carding || madeCards} onclick={makeCards}>{madeCards ? 'Cards made' : carded.length ? 'Make cards from my other misses' : 'Make cards from my misses'}</button>{/if}
					</div>
					{#if carded.length}<p class="dx-hint">{carded.length === 1 ? 'The one you were sure about is a card now' : `The ${carded.length} you were sure about are cards now`}; {carded.length === 1 ? 'it comes' : 'they come'} back in your next review.</p>{/if}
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
								{i + 1} · {verdict(a)}{sureWords(a)}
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
		grid-template-columns: minmax(0, 1fr);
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
		grid-template-columns: minmax(0, 1fr);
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
	.dx-link.see {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		color: var(--dx-ink-3);
	}
	.dx-link.see:hover {
		color: var(--dx-ink-2);
	}
	.see :global(svg) {
		transition: transform 160ms var(--dx-ease);
	}
	.see.open :global(svg) {
		transform: rotate(90deg);
	}
	.acts {
		inline-size: 100%;
	}
	.dx-link.quiet {
		color: var(--dx-ink-3);
	}
	.dx-link.quiet:hover {
		color: var(--dx-ink-2);
	}
	.logwrap {
		inline-size: 100%;
		display: grid;
		gap: 8px;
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
		inline-size: min(720px, 100%);
		display: grid;
		gap: 20px;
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
		gap: 4px;
	}
	.pick {
		position: relative;
		isolation: isolate;
		display: flex;
		align-items: center;
		gap: 12px;
		min-block-size: var(--dx-tap);
		padding: 8px 12px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: var(--dx-sunk);
		color: var(--dx-ink);
		font: inherit;
		font-size: 15px;
		text-align: start;
		cursor: pointer;
	}
	.pick.on {
		border-color: var(--dx-accent);
	}
	.pick .text {
		flex: 1;
		min-inline-size: 0;
	}
	/* as in ChoiceList: a figure in a choice is a small still picture */
	.pick .text :global(.fig) {
		max-inline-size: 280px;
		margin: 6px 0 0;
		pointer-events: none;
	}
	.pick .text :global(.fig .slide) {
		display: none;
	}
	.typed {
		font-size: 16px;
	}
	.given {
		display: grid;
		gap: 3px;
		padding: 10px 12px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: var(--dx-sunk);
	}
	/* "Not sure" and "I don't know": side by side, the same size, as in Find what you know */
	.passes {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 8px;
	}
	.passes button {
		position: relative;
		isolation: isolate;
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 10px;
		min-block-size: var(--dx-tap);
		padding: 8px 14px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: var(--dx-pane-solid);
		font-family: var(--dx-mono);
		font-size: 12px;
		color: var(--dx-ink-2);
		cursor: pointer;
	}
	.passes button:disabled {
		opacity: 0.55;
		cursor: default;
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
		margin: 0;
		font-family: var(--dx-mono);
		font-size: 12px;
		text-transform: uppercase;
		letter-spacing: 0.04em;
		color: var(--dx-ink-2);
	}
	.verdict.good {
		color: var(--dx-accent-ink);
	}
	.verdict .dx-label {
		text-transform: none;
		letter-spacing: 0;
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
		grid-template-columns: minmax(0, 1fr);
		gap: 12px;
	}
	.score {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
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
		font-family: var(--dx-mono);
		font-size: 12px;
	}
	.objs {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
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
		grid-template-columns: minmax(0, 1fr);
		gap: 6px;
	}
	.review li {
		display: grid;
		gap: 10px;
		padding: 14px 16px;
	}
	.review li.good {
		border-color: color-mix(in oklch, var(--dx-accent) 45%, var(--dx-line));
	}
	.review li.bad {
		border-style: dashed;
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
