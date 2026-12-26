<script lang="ts">
	import Button from '#lib/dx/Button.svelte';
	import DitherFill from '#lib/dx/DitherFill.svelte';
	import DotField from '#lib/dx/DotField.svelte';
	import Loader from '#lib/dx/Loader.svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import { ink } from '#lib/dx/theme.svelte.ts';
	import { goto } from '$app/navigation';
	import PrimingQuestion from './PrimingQuestion.svelte';
	import PrimingSort from './PrimingSort.svelte';
	import PrimingResult from './PrimingResult.svelte';
	import { api } from '#lib/api/client.ts';
	import { message, type CourseStore } from '#lib/api/events.svelte.ts';
	import type { Familiarity, PrimingAnswer, PrimingMode } from '#lib/api/bindings.ts';
	import { viewTab, type DockSize } from '#lib/dock.svelte.ts';
	import { startPriming } from '#lib/actions.ts';
	import { topoOrder } from '#lib/model.ts';
	import { isAnswered, isOpen, planLine } from '#lib/priming.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { untrack } from 'svelte';

	/**
	 * Find what you know, as a dock view. Beside the map (side or half), the map colours each unit as the answers come
	 * in; expanded to full screen it is the focused layout: a thin progress line with the count, one wide reading
	 * column, the plan line and "Good enough" in the foot. Preparing (the first question shows as soon as it's
	 * written), one question at a time (how sure before Check, then its feedback and Next) or the self-sort list, and
	 * the result, which goes on the map by itself once every unit has its level. Closing the tab leaves an open session
	 * running; it resumes here. A question flagged as wrong or unclear goes at once (its unit's questions are written
	 * again when an agent can); the top line counts the flags with Undo until the session ends.
	 */
	let { store, size }: { store: CourseStore; size: DockSize } = $props();

	const g = $derived(store.graph.value!);
	const compact = $derived(size === 'side');
	const full = $derived(size === 'full');

	const result = $derived(store.primingResult);
	const open = $derived(isOpen(store.priming.value) ? store.priming.value : null);
	const s = $derived(open ?? result?.session ?? null);
	const scopeUnits = $derived.by(() => {
		if (!s) return [];
		const ids = new Set(s.unitIds);
		return topoOrder(g.units, g.prereqs)
			.filter((id) => ids.has(id))
			.map((id) => g.units.find((u) => u.id === id)!);
	});
	const whole = $derived(!!s && s.unitIds.length >= g.units.length);
	const scopeWords = $derived.by(() => {
		if (!s) return '';
		const n = s.unitIds.length;
		if (whole) return `the whole course · ${n} ${n === 1 ? 'unit' : 'units'}`;
		const last = scopeUnits.at(-1)?.title ?? 'this unit';
		return n === 1 ? `just ${last}` : `${last} and the ${n - 1} ${n === 2 ? 'unit' : 'units'} it builds on`;
	});
	const beliefs = $derived(new Map(open?.beliefs.map((b) => [b.unitId, b.level]) ?? []));

	let busy = $state<'answer' | 'next' | 'struggling' | 'flag' | 'finish' | 'stop' | 'restart' | null>(null);
	let error = $state<string | null>(null);
	let stopping = $state(false);
	/** What the question area shows: an answer's feedback, or the question being asked. */
	const shown = $derived(open ? (open.feedback?.question ?? (open.status === 'ready' ? open.current : null)) : null);

	$effect(() => {
		store.priming.ensure();
	});

	/** How far along: answers given out of about how many there will be; the sort, by units placed. */
	const progress = $derived.by(() => {
		if (result && !open) return 1;
		if (!open) return 0;
		if (open.mode === 'selfSort') return scopeUnits.length ? scopeUnits.filter((u) => beliefs.get(u.id)).length / scopeUnits.length : 0;
		if (open.status === 'ready' && !open.current && !open.feedback) return 1;
		const total = open.answered + open.remainingEstimate;
		return total ? open.answered / total : 0;
	});
	const count = $derived.by(() => {
		if (!open) return null;
		if (open.mode === 'selfSort') return `${scopeUnits.filter((u) => beliefs.get(u.id)).length} / ${scopeUnits.length} sorted`;
		return open.answered ? `${open.answered} answered` : null;
	});
	const more = $derived(
		open?.mode === 'questions' && open.status === 'ready' && open.current ? (open.remainingEstimate > 0 ? `About ${open.remainingEstimate} more` : 'Almost done') : null
	);

	async function run<T>(what: NonNullable<typeof busy>, fail: string, f: () => Promise<T>): Promise<T | undefined> {
		if (busy) return;
		busy = what;
		error = null;
		try {
			return await f();
		} catch (e) {
			error = `${fail}: ${message(e)}`;
		} finally {
			busy = null;
		}
	}

	const answer = (a: PrimingAnswer) => open && run('answer', 'That answer didn’t go through', async () => store.setPriming(await api.answerPriming(open.id, a)));
	/** The feedback read, with the learner's note: the answer counts and the next question comes. */
	const next = (note: string) =>
		open?.feedback && run('next', 'That didn’t go through', async () => store.setPriming(await api.nextPriming(open.id, { questionId: open.feedback!.question.id, note })));
	/** "I'm struggling with this": the unit moves up the plan and the tutor starts there. Pressed again, taken back. */
	const struggling = (on: boolean) =>
		open &&
		shown &&
		run('struggling', 'Couldn’t mark it', async () => {
			store.setPriming(await api.strugglingPriming(open.id, { questionId: shown.id, struggling: on }));
			void store.graph.load();
			void store.plan.load();
		});

	/** "Flag: wrong or unclear" on the question on screen, or Undo on the last flag. */
	const flag = (questionId: string, on: boolean) =>
		open && run('flag', on ? 'Couldn’t flag it' : 'Couldn’t take the flag off', async () => store.setPriming(await api.flagPriming(open.id, questionId, { flagged: on })));

	/** A level picked by hand (the self-sort list, or a change once the questions are done). */
	async function rate(unitId: string, level: Familiarity) {
		if (!open) return;
		try {
			store.setPriming(await api.ratePriming(open.id, { unitId, level }));
		} catch (e) {
			error = `Couldn’t change it: ${message(e)}`;
		}
	}

	const finish = () =>
		open &&
		run('finish', 'Couldn’t finish', async () => {
			const r = await api.finishPriming(open.id);
			store.primingResult = r;
			store.setPriming(r.session);
			void store.graph.load();
			void store.plan.load();
		});

	// the test is over: its result goes on the map without another press (after a failure, the button tries again)
	$effect(() => {
		if (open && isAnswered(open) && !busy && !error) untrack(finish);
	});

	/** Stop without saving: the session is dropped and the map is as it was. */
	async function stop() {
		if (!open) return;
		await run('stop', 'Couldn’t stop', async () => {
			await api.abandonPriming(open.id);
			store.priming.value = null;
			void store.graph.load();
			void store.plan.load();
			close();
		});
		stopping = false;
	}

	/** After a failure: closes the session and starts again over the same units, with questions or by sorting. */
	async function restart(mode: PrimingMode) {
		if (!open || busy) return;
		const ids = whole ? [] : open.unitIds;
		busy = 'restart';
		try {
			await api.abandonPriming(open.id);
		} catch {
			// the failed session may already be closed on the server; starting again is what matters
		}
		store.priming.value = null;
		busy = null;
		await startPriming(store, ids, mode);
	}

	/** The tab goes; an open session keeps going and opens here again. */
	function close() {
		if (!open) store.primingResult = null;
		ui.dock.closeTab(store.id, viewTab('priming'));
	}
</script>

<section class="prime" class:compact class:full aria-label="Find what you know">
	<div class="progress" role="progressbar" aria-label="How far along" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(progress * 100)}>
		<div class="bar" style:inline-size={`${progress * 100}%`}><DitherFill ramp="right" from={0.3} to={1} cell={2} colors={ink.sweep} /></div>
	</div>
	<header class="top">
		<span class="dx-label scope">{whole || !s ? 'find what you know' : 'check what you still know'}{scopeWords ? ` · ${scopeWords}` : ''}</span>
		{#if open?.flagged.length}
			<span class="flags dx-label"
				>{open.flagged.length} flagged · <button type="button" class="dx-link" disabled={!!busy} onclick={() => flag(open.flagged.at(-1)!, false)}>Undo</button></span
			>
		{/if}
		{#if count}<span class="count dx-label num">{count}</span>{/if}
	</header>

	<div class="stage" aria-live="polite">
		<div class="col">
			{#if result && !open}
				<h2 class="dx-title head">Here’s what you already know</h2>
				<PrimingResult
					{store}
					{result}
					onplan={() => {
						store.primingResult = null;
						close();
						void goto(`/c/${store.id}/progress`);
					}}
					onclose={close}
				/>
			{:else if open}
				{#if shown}
					{#key shown.id}
						<PrimingQuestion
							question={shown}
							feedback={open.feedback}
							{compact}
							busy={busy === 'answer' || busy === 'next' || busy === 'struggling' || busy === 'flag' ? busy : null}
							onanswer={answer}
							onnext={next}
							onstruggling={struggling}
							onflag={() => flag(shown.id, true)}
						/>
					{/key}
				{:else if open.status === 'preparing' && open.answered > 0}
					<div class="note" in:dissolve={{ duration: 200 }}>
						<p class="wait"><Loader kind="spiral" size={20} label="Writing more questions" /> Writing more questions…</p>
						<p class="dx-hint">The next one shows up here as soon as it’s ready. What you’ve answered already shapes the plan.</p>
					</div>
				{:else if open.status === 'preparing'}
					<div class="note" in:dissolve={{ duration: 200 }}>
						<div class="field" aria-hidden="true"><DotField energy={0.8} /></div>
						<p class="wait"><Loader kind="spiral" size={20} label="Writing questions" /> Writing questions for {open.unitIds.length} {open.unitIds.length === 1 ? 'unit' : 'units'}…</p>
						<p class="dx-hint">The first question shows up here as soon as it’s ready; the rest are written while you answer. You can close this tab, it keeps going.</p>
					</div>
				{:else if open.status === 'failed'}
					<div class="dx-error" role="alert">
						<span>Couldn’t write the questions{open.error ? `: ${open.error}` : '.'}</span>
						<button type="button" class="dx-link" disabled={!!busy} onclick={() => restart(open.mode)}>Try again</button>
						<button type="button" class="dx-link" disabled={!!busy} onclick={() => restart('selfSort')}>Sort them myself</button>
					</div>
				{:else if open.mode === 'selfSort'}
					<h2 class="dx-title head">What do you already know?</h2>
					<PrimingSort units={scopeUnits} levels={beliefs} onrate={rate} />
				{:else if !isAnswered(open) || error}
					<div class="enough" in:dissolve={{ duration: 200 }}>
						<h2 class="dx-title head">That’s everything I needed to ask.</h2>
						<p class="dx-hint">Here’s where your answers put each unit. Set any that are missing or look wrong, then plan with this.</p>
						<PrimingSort units={scopeUnits} levels={beliefs} onrate={rate} brief />
					</div>
				{/if}
				{#if error}<div class="dx-error" role="alert"><span>{error}</span></div>{/if}
			{:else if store.priming.value === undefined}
				<div class="note"><Loader kind="breathe" size={20} label="Opening" /></div>
			{:else}
				<div class="note">
					<p class="dx-hint">Nothing is being checked right now.</p>
					<div class="row">
						<Button variant="primary" onclick={() => startPriming(store)}>Find what you know</Button>
						<Button variant="quiet" onclick={close}>Close</Button>
					</div>
				</div>
			{/if}
		</div>
	</div>

	{#if open}
		<div data-footer class="foot">
			<div class="col bar-row">
				<p class="line num" aria-live="off">
					{#if more}<span class="more">{more}</span><span class="sep" aria-hidden="true">·</span>{/if}
					<span>{planLine(open.planMinutesBefore, open.planMinutesNow)}</span>
				</p>
				{#if stopping}
					<div class="row" transition:dissolve={{ duration: 140 }}>
						<span class="dx-hint">Stop without saving anything?</span>
						<Button variant="quiet" onclick={() => (stopping = false)}>Keep going</Button>
						<Button variant="secondary" busy={busy === 'stop'} onclick={stop}>Stop</Button>
					</div>
				{:else}
					<div class="row">
						<button type="button" class="dx-link" disabled={!!busy} onclick={() => (stopping = true)}>Stop</button>
						<Button
							variant={open.current || open.mode === 'selfSort' || open.status === 'preparing' ? 'secondary' : 'primary'}
							busy={busy === 'finish'}
							disabled={!!busy || (open.status === 'preparing' && open.answered === 0)}
							onclick={finish}
						>
							{open.mode === 'selfSort' ? 'Done, plan with this' : open.current || open.status === 'preparing' ? 'Good enough, plan with this' : 'Plan with this'}
						</Button>
					</div>
				{/if}
			</div>
		</div>
	{/if}
</section>

<style>
	.prime {
		min-block-size: 0;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		grid-template-rows: auto auto minmax(0, 1fr) auto;
	}
	.progress {
		position: relative;
		block-size: 4px;
		background: var(--dx-line);
	}
	.full .progress {
		block-size: 6px;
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
		padding: 8px 16px;
		border-block-end: 1px solid var(--dx-line);
	}
	.scope {
		flex: 1;
		min-inline-size: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.count {
		flex: none;
		font-variant-numeric: tabular-nums;
	}
	.flags {
		flex: none;
		color: var(--dx-wrong-ink);
	}
	/* one reading column, the same width in the stage and the foot */
	.col {
		inline-size: min(760px, 100%);
		min-inline-size: 0;
		margin-inline: auto;
	}
	.full .col {
		inline-size: min(900px, 100%);
	}
	.stage {
		min-block-size: 0;
		overflow-y: auto;
		overscroll-behavior: contain;
		padding: 24px clamp(16px, 4vw, 40px) 32px;
	}
	.compact .stage {
		padding: 16px 16px 24px;
	}
	.full .stage {
		padding: clamp(16px, 5vh, 56px) clamp(14px, 5vw, 64px) 48px;
	}
	.stage .col {
		display: grid;
		gap: 20px;
		align-content: start;
	}
	.head {
		font-size: 24px;
		line-height: 1.2;
	}
	.full .head {
		font-size: clamp(28px, 3vw, 40px);
	}
	.note {
		display: grid;
		gap: 14px;
		margin-block-start: 4vh;
	}
	.field {
		position: relative;
		block-size: 100px;
	}
	.wait {
		display: flex;
		align-items: center;
		gap: 12px;
		font-size: 19px;
	}
	.full .wait {
		font-size: clamp(20px, 2vw, 26px);
	}
	.enough {
		display: grid;
		gap: 14px;
	}
	.foot {
		padding: 12px clamp(16px, 4vw, 40px) calc(12px + env(safe-area-inset-bottom));
		border-block-start: 1px solid var(--dx-line);
		background: var(--dx-pane-solid);
	}
	.compact .foot {
		padding-inline: 16px;
	}
	.bar-row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: 10px 16px;
	}
	.line {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px 10px;
		min-inline-size: 0;
		margin: 0;
		font-size: 14px;
		color: var(--dx-ink);
	}
	.more {
		color: var(--dx-ink-2);
	}
	.sep {
		color: var(--dx-ink-3);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px 14px;
	}
	.compact .bar-row .row {
		inline-size: 100%;
		justify-content: space-between;
	}
	.dx-link:disabled {
		opacity: 0.5;
		cursor: default;
	}
</style>
