<script lang="ts">
	import { goto } from '$app/navigation';
	import ArrowLeft from '@lucide/svelte/icons/arrow-left';
	import GraduationCap from '@lucide/svelte/icons/graduation-cap';
	import Layers from '@lucide/svelte/icons/layers';
	import Lock from '@lucide/svelte/icons/lock';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import Wrench from '@lucide/svelte/icons/wrench';
	import ScanSearch from '@lucide/svelte/icons/scan-search';
	import BadgeCheck from '@lucide/svelte/icons/badge-check';
	import Flag from '@lucide/svelte/icons/flag';
	import PencilLine from '@lucide/svelte/icons/pencil-line';
	import Lightbulb from '@lucide/svelte/icons/lightbulb';
	import Repeat from '@lucide/svelte/icons/repeat';
	import Pencil from '@lucide/svelte/icons/pencil';
	import Waypoints from '@lucide/svelte/icons/waypoints';
	import Plus from '@lucide/svelte/icons/plus';
	import LifeBuoy from '@lucide/svelte/icons/life-buoy';
	import Trash2 from '@lucide/svelte/icons/trash-2';
	import Route from '@lucide/svelte/icons/route';
	import Button from '#lib/dx/Button.svelte';
	import Sheet from '#lib/dx/Sheet.svelte';
	import { theme } from '#lib/dx/theme.svelte.ts';
	import { NARROW_COLUMN, SIDE_LIST, sideFits } from '#lib/dx/width.ts';
	import Markdown from '#lib/components/Markdown.svelte';
	import { api } from '#lib/api/client.ts';
	import { live, message, type CourseStore } from '#lib/api/events.svelte.ts';
	import type { UnitStatus } from '#lib/api/bindings.ts';
	import { learnWithTutor, newQuiz, reviewUnits, startPriming } from '#lib/actions.ts';
	import { ancestors } from '#lib/model.ts';
	import { studies } from '#lib/options.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import UnitMenu, { type Icon, type MenuItem } from './UnitMenu.svelte';
	import UnitCards from './UnitCards.svelte';
	import UnitForm from './UnitForm.svelte';
	import UnitLinks from './UnitLinks.svelte';
	import UnitNotes from './UnitNotes.svelte';
	import UnitGoals from './UnitGoals.svelte';
	import UnitParts from './UnitParts.svelte';
	import LevelChip from './LevelChip.svelte';
	import { parseNotes, partAnchor, type Form } from './notes.ts';
	import { foldOpen } from './fold.ts';
	import { goalRows, nextStep, type Next } from './goals.ts';
	import Staircase from '#lib/components/levels/Staircase.svelte';
	import { aboutLine, unitHref } from './unit.ts';

	/**
	 * A unit's own page. A short head: its level as a chip (which opens the staircase under the head), its title, one
	 * line about it, the one step to take now and More (the other steps, every other way to study it, and changing the
	 * unit itself). Then its summary cut to two lines, its goals folded under one line, the notes' parts (a bar that
	 * stays on top, or a list down the margin on their left where there's room: `theme.parts`), the notes (`#notes`)
	 * and its cards (`#cards`). Wide, or a centred readable column (`theme.width`). The route keys it on the unit, so
	 * another unit starts fresh.
	 */
	let { store, unitId }: { store: CourseStore; unitId: string } = $props();
	const hid = $props.id();

	// the room the page has, for the parts on the left
	let room = $state(0);
	const fits = $derived(sideFits(room, theme.width));
	const aside = $derived(theme.parts === 'left' && fits);

	const g = $derived(store.graph.value!);
	const unit = $derived(g.units.find((u) => u.id === unitId));
	const st = $derived(g.states.find((s) => s.unitId === unitId));
	const status = $derived<UnitStatus>(st?.status ?? 'ready');
	const blockers = $derived(st?.blockedBy ?? []);
	const agentOff = $derived(live.agent.value?.available === false);
	const quick = $derived(g.course.quick ?? false);
	const opts = $derived(studies(g.course));
	// what you knew before, and checking or proving it: not on a quick cram, nor with the pretest off
	const placing = $derived(!quick && opts.pretest);
	const proven = $derived(!!unit && (unit.testedOut || unit.masteredAt !== null));
	const knewIt = $derived(placing && !proven && unit?.prior?.level === 'known');
	const branch = $derived(ancestors(g.prereqs, unitId));
	// a lesson on it was started: Learn goes back to it
	const tutorChat = $derived(g.chats.some((c) => c.role === 'tutor' && c.parentId === null && c.unitIds.includes(unitId)));
	const started = $derived(status === 'learning' || tutorChat);

	// its cards, folded under one line unless this device kept them open; the Cards pill and Add a card open them
	const CARDS_KEY = 'cram.unit.cards';
	let cardsOpen = $state(foldOpen(localStorage.getItem(CARDS_KEY)));
	$effect(() => localStorage.setItem(CARDS_KEY, cardsOpen ? 'open' : 'folded'));

	// ── its notes: the form read last is kept for every unit ──
	const FORM_KEY = 'cram.notes.form';
	const FORMS: readonly string[] = ['detailed', 'summary', 'interactive'];
	let form = $state<Form>((() => {
		const v = localStorage.getItem(FORM_KEY);
		return v && FORMS.includes(v) ? (v as Form) : 'detailed';
	})());
	$effect(() => localStorage.setItem(FORM_KEY, form));
	const notesRes = $derived(store.notesOf(unitId));
	const notes = $derived(notesRes.value);
	const text = $derived(notes ? (form === 'summary' ? notes.summary : notes.detailed) : '');
	const parsed = $derived(text ? parseNotes(text) : null);
	// the parts on the page, in the form shown (Summary keeps the Detailed headings)
	const parts = $derived(parsed?.ok ? parsed.notes.parts.map((p, i) => ({ title: p.title, goals: p.goals, id: partAnchor(i, p.title) })) : []);
	// as many as the cards list under the notes shows
	const cardList = $derived(store.cardsOf(unitId));
	const cardCount = $derived(opts.flashcards ? (cardList.value?.length ?? st?.cardsTotal ?? 0) : null);

	// each goal: the part that covers it, how well you know it from your graded answers
	$effect(() => store.insights.ensure());
	const goals = $derived(unit ? goalRows(unit.objectives, parts, store.insights.value?.weakObjectives ?? [], unitId) : []);

	const title = (id: string) => g.units.find((u) => u.id === id)?.title ?? 'Unit';
	const mapHref = $derived(`/c/${store.id}?from=${encodeURIComponent(unitId)}`);

	// ── its level, as a chip that opens the staircase ──
	$effect(() => store.levels.ensure());
	const level = $derived(store.levels.value?.find((x) => x.unitId === unitId));
	let levelOpen = $state(false);

	// ── the one step to take now ──
	const due = $derived(st?.cardsDue ?? 0);
	function review() {
		if (due) reviewUnits(store.id, [unitId]);
		else reviewUnits(store.id, [unitId, ...branch], true);
	}
	const next = $derived(level ? nextStep({ due, level, started, knewIt, proven, cards: opts.flashcards }) : null);
	const NEXT: Record<Next['key'], { icon: Icon; about: string; agents: boolean }> = {
		fix: { icon: Wrench, about: 'A fresh twin of each miss', agents: false },
		review: { icon: Layers, about: 'Its cards ready to review', agents: false },
		prove: { icon: BadgeCheck, about: 'Pass a short quiz and it counts as mastered', agents: true },
		learn: { icon: GraduationCap, about: 'A lesson in the dock, at your pace', agents: true },
		quiz: { icon: PencilLine, about: 'Five questions at the next level', agents: true },
		'review-all': { icon: Repeat, about: 'Its cards, ready or not', agents: false },
		practice: { icon: PencilLine, about: 'Questions on it whenever you like', agents: true }
	};
	let taking = $state(false);
	async function take(n: Next) {
		if (n.key === 'review' || n.key === 'review-all') return review();
		if (n.key === 'prove') return newQuiz(store, 'placement', [unitId]);
		if (n.key === 'practice') return newQuiz(store, 'practice', [unitId]);
		if (n.key === 'learn') return void learnWithTutor(store, unitId);
		// the staircase's Fix and Quiz me
		taking = true;
		try {
			const q = n.key === 'fix' ? await api.fixLevel(unitId) : await api.quizAtLevel(unitId);
			store.upsertQuiz(q);
			await goto(`/c/${store.id}/quiz/${q.id}`);
		} catch (err) {
			ui.say(`Couldn’t ${n.key === 'fix' ? 'open the fixes' : 'start the quiz'}: ${message(err)}`);
		} finally {
			taking = false;
		}
	}

	// ── the summary, two lines until More ──
	let summaryOpen = $state(false);
	let clamped = $state(false);
	function measure(el: HTMLElement) {
		const ro = new ResizeObserver(() => {
			if (!summaryOpen) clamped = el.scrollHeight > el.clientHeight + 1;
		});
		ro.observe(el);
		return () => ro.disconnect();
	}

	// ── Study: every other way, in the order you'd reach for them ──
	/** Find what you know runs beside the map, so the map colours in as you answer. */
	async function check(ids: string[]) {
		await goto(mapHref);
		await startPriming(store, ids);
	}
	const study = $derived.by((): MenuItem[] => {
		const agents = agentOff ? 'The agents are off' : undefined;
		const out: MenuItem[] = [
			{ key: 'path', label: 'Notes → Quiz → Fix → Level', about: 'Work through it one screen at a time.', icon: Route, run: () => void goto(`${unitHref(store.id, unitId)}/path`) }
		];
		// a quick cram is one thing gone over with the tutor: nothing to place or prove
		if (placing) {
			out.push({ key: 'check', label: 'Check what I still know', about: 'A few quick questions; the map colours in what you know.', icon: ScanSearch, run: () => void check([unitId]) });
			if (branch.length)
				out.push({
					key: 'check-branch',
					label: 'Check it with what it builds on',
					about: `This unit and the ${branch.length} ${branch.length === 1 ? 'unit' : 'units'} under it.`,
					icon: ScanSearch,
					run: () => void check([unitId, ...branch])
				});
		}
		if (!proven && placing) out.push({ key: 'prove', label: 'Prove it', about: 'Already know it? Pass a short quiz and it counts as mastered.', icon: BadgeCheck, run: () => newQuiz(store, 'placement', [unitId]), off: agents });
		if (!proven)
			out.push({
				key: 'checkpoint',
				label: quick ? 'Check yourself' : 'Checkpoint quiz',
				about: quick ? 'A short quiz on it; passing marks it learned.' : 'Passing masters it and opens what it unlocks.',
				icon: Flag,
				run: () => newQuiz(store, 'checkpoint', [unitId]),
				off: agents
			});
		out.push({ key: 'practice', label: 'Practice quiz', about: 'Questions on it whenever you like.', icon: PencilLine, run: () => newQuiz(store, 'practice', [unitId]), off: agents });
		if (!started && !proven && placing)
			out.push({ key: 'pretest', label: 'Pretest', about: 'Before the lesson: shows what to look out for. The score doesn’t count.', icon: Lightbulb, run: () => newQuiz(store, 'pretest', [unitId]), off: agents });
		if (opts.flashcards)
			out.push({
				key: 'review-all',
				label: 'Review all its cards',
				about: branch.length ? 'Its cards and those of what it builds on, ready or not.' : 'Its cards, ready or not.',
				icon: Repeat,
				run: () => reviewUnits(store.id, [unitId, ...branch], true),
				off: st?.cardsTotal ? undefined : 'No cards yet',
				rule: true
			});
		return out;
	});

	// ── More: the head's other steps, then Study, then Edit; never the step the head already shows ──
	const more = $derived.by((): MenuItem[] => {
		const steps: MenuItem[] = [];
		if (opts.flashcards && due) steps.push({ key: 'review', label: 'Review · ready', about: `Its ${due} ${due === 1 ? 'card' : 'cards'} ready to review.`, icon: Layers, run: review });
		steps.push({
			key: 'learn',
			label: tutorChat ? 'Continue' : 'Learn',
			about: tutorChat ? 'Back to your lesson on it, in the dock.' : 'A lesson in the dock, at your pace.',
			icon: GraduationCap,
			run: () => void learnWithTutor(store, unitId),
			off: agentOff && !tutorChat ? 'The agents are off' : undefined
		});
		const ruled = (list: MenuItem[]) => list.map((it, i) => (i === 0 ? { ...it, rule: true } : it));
		const out = [...steps, ...ruled(study), ...ruled(edits)].filter((it) => it.key !== next?.key);
		return out.map((it, i) => (i === 0 && it.rule ? { ...it, rule: false } : it));
	});

	// ── Edit: the unit itself ──
	let editing = $state(false);
	let linking = $state(false);
	let adding = $state(false);
	let deleting = $state(false);
	const edits = $derived.by((): MenuItem[] => {
		if (!unit) return [];
		return [
			{ key: 'details', label: 'Edit details', about: 'Title, summary, objectives, module, time, weight.', icon: Pencil, run: () => (editing = true) },
			...(g.units.length > 1 ? [{ key: 'links', label: 'Needs and unlocks', about: 'Its place on the map.', icon: Waypoints, run: () => (linking = true) }] : []),
			...(opts.flashcards ? [{ key: 'card', label: 'Add a card', icon: Plus, run: () => (adding = true) }] : []),
			{
				key: 'struggling',
				label: 'I’m struggling with this',
				about: unit.struggling ? 'The plan teaches it earlier and the tutor starts here. Turn it off once it clicks.' : 'The plan teaches it earlier, and the tutor starts here.',
				icon: LifeBuoy,
				checked: unit.struggling,
				off: struggleBusy ? 'Saving…' : undefined,
				run: () => void setStruggling(!unit.struggling),
				rule: true
			},
			{ key: 'delete', label: 'Delete this unit…', icon: Trash2, run: () => (deleting = true), warn: true, rule: true }
		];
	});

	// "I'm struggling with this" on the whole unit: the plan teaches it earlier and the tutor starts here; off clears it
	let struggleBusy = $state(false);
	async function setStruggling(on: boolean) {
		if (!unit) return;
		struggleBusy = true;
		try {
			const u = await api.setStruggling(unit.id, { struggling: on });
			const i = g.units.findIndex((x) => x.id === u.id);
			if (i >= 0) g.units[i] = u;
			void store.plan.load();
		} catch (err) {
			ui.say(`Couldn’t change it: ${message(err)}`);
		} finally {
			struggleBusy = false;
		}
	}

	let removing = $state(false);
	async function removeUnit() {
		if (!unit) return;
		removing = true;
		try {
			await api.deleteUnit(unit.id);
			deleting = false;
			await goto(`/c/${store.id}`);
			void store.graph.load();
		} catch (err) {
			ui.say(`Couldn’t delete the unit: ${message(err)}`);
		} finally {
			removing = false;
		}
	}

</script>

{#snippet unitLinks(ids: string[])}
	{#each ids as id, i (id)}{i > 0 ? (i === ids.length - 1 ? ' and ' : ', ') : ''}<a href={unitHref(store.id, id)}>{title(id)}</a>{/each}
{/snippet}

<section
	class="screen dx-pane"
	class:narrow={theme.width === 'narrow'}
	class:aside
	style:--narrow="{NARROW_COLUMN}px"
	style:--list-room="{SIDE_LIST.edge + SIDE_LIST.width + SIDE_LIST.gap}px"
	bind:clientWidth={room}
	aria-label={unit ? `Unit: ${unit.title}` : 'Unit'}
>
	<div class="top">
		<a class="back dx-soft" href={mapHref}><ArrowLeft aria-hidden="true" />Map</a>
	</div>

	{#if !unit}
		<div class="gone">
			<h1 class="dx-title">This unit was removed</h1>
			<p class="dx-soft">It isn’t on the map any more. <a href={`/c/${store.id}`}>Back to the map</a></p>
		</div>
	{:else}
		<header class="hero">
			<div class="words">
				{#if level || knewIt || unit.struggling}
					<span class="chips">
						{#if level}<LevelChip level={level.level} bind:open={levelOpen} controls={`${hid}-level`} />{/if}
						{#if knewIt}<span class="dx-chip" style:--tone="var(--dx-accent-ink)" title="You know it already; Prove it confirms it">known</span>{/if}
						{#if unit.struggling}
							<span class="dx-chip" style:--tone="var(--dx-a2)" title="You said this one is hard for you: the plan teaches it earlier and the tutor starts here"
								><span class="dx-dot" aria-hidden="true"></span>struggling</span
							>
						{/if}
					</span>
				{/if}
				<h1 class="dx-title name">{unit.title}</h1>
				<span class="dx-faint line">{aboutLine(unit, quick)}</span>
			</div>
			<div class="go">
				{#if next}
					{@const n = NEXT[next.key]}
					{@const off = n.agents && agentOff}
					<Button variant="primary" busy={taking} disabled={off} title={off ? 'The agents are off' : n.about} onclick={() => void take(next)}>
						{#snippet icon()}<n.icon />{/snippet}
						{next.label}
					</Button>
				{/if}
				<UnitMenu label="More" icon={Ellipsis} items={more} />
			</div>
		</header>
		{#if levelOpen}<div id={`${hid}-level`}><Staircase {store} unitId={unit.id} /></div>{/if}

		{#if status === 'locked' && blockers.length}
			<section class="why" aria-labelledby={`${hid}-why`}>
				<p id={`${hid}-why`}><Lock size={13} aria-hidden="true" /><strong>Locked until you master {@render unitLinks(blockers)}.</strong></p>
				<p class="dx-soft">
					Pass {blockers.length === 1 ? 'its' : 'their'} checkpoint to open it{#if placing}, or Prove it if you already know {blockers.length === 1 ? 'it' : 'them'}{/if}.
				</p>
			</section>
		{:else if blockers.length && !proven}
			<p class="dx-hint">
				Open early: {@render unitLinks(blockers)}
				{blockers.length === 1 ? 'isn’t' : 'aren’t'} mastered yet{g.course.settings.gating === 'soft' ? ', so it may help to learn first.' : ', so the lesson starts with a quick refresher.'}
			</p>
		{/if}

		{#if unit.summary}
			<div class="sum">
				<div class="summary" class:clamp={!summaryOpen} {@attach measure}><Markdown text={unit.summary} /></div>
				{#if clamped || summaryOpen}<button type="button" class="dx-link more" aria-expanded={summaryOpen} aria-label="The whole summary" onclick={() => (summaryOpen = !summaryOpen)}>{summaryOpen ? 'Less' : 'More'}</button>{/if}
			</div>
		{:else if !unit.objectives.length}
			<p class="dx-hint">Nothing written yet. <button type="button" class="dx-link" onclick={() => (editing = true)}>Add a summary</button></p>
		{/if}

		{#if goals.length}<UnitGoals rows={goals} />{/if}
		<UnitParts {parts} cards={cardCount} {fits} oncards={() => (cardsOpen = true)} />

		<UnitNotes {store} {unitId} {notes} {parsed} bind:form {agentOff} />

		{#if opts.flashcards}<div id="cards"><UnitCards {store} {unit} bind:adding bind:open={cardsOpen} /></div>{/if}
	{/if}
</section>

{#if unit && editing}<UnitForm {store} {unit} onclose={() => (editing = false)} />{/if}

{#if unit && linking}
	<Sheet title="Needs and unlocks" about={unit.title} onclose={() => (linking = false)} width={560}>
		<UnitLinks
			{store}
			{unitId}
			onopen={(id) => {
				linking = false;
				void goto(unitHref(store.id, id));
			}}
		/>
	</Sheet>
{/if}

{#if unit && deleting}
	<Sheet title="Delete this unit?" about={unit.title} onclose={() => (deleting = false)} width={460}>
		<p class="dx-soft">Its cards and links go too. Chats stay.</p>
		{#snippet footer()}
			<Button variant="quiet" onclick={() => (deleting = false)}>Keep it</Button>
			<Button variant="secondary" busy={removing} onclick={removeUnit}>Delete this unit</Button>
		{/snippet}
	</Sheet>
{/if}

<style>
	/* sized to the room it has beside the sidebar and the dock (the route's container), not to the window */
	.screen {
		position: absolute;
		inset: 0;
		overflow: auto;
		display: grid;
		grid-template-columns: minmax(0, 1360px);
		justify-content: center;
		align-content: start;
		gap: 26px;
		/* no padding on top: the bar of parts sticks to the very top of the scroller, and sticking respects it */
		padding: 0 44px 40px;
	}
	/* Narrow: a centred column of readable line length, the maths and figures included */
	.screen.narrow {
		grid-template-columns: minmax(0, var(--narrow));
	}
	/* Wide with the parts on the left: the page gives their list a slim column of its own (Narrow, the margin holds it) */
	.screen.aside:not(.narrow) {
		padding-inline-start: var(--list-room);
	}
	/* a place the page goes to lands under the bar of parts, not behind it; with the parts on the left, near the top */
	.screen :global(:is(#notes, [data-part], #cards)) {
		scroll-margin-block-start: 64px;
	}
	.screen.aside :global(:is(#notes, [data-part], #cards)) {
		scroll-margin-block-start: 26px;
	}
	.top {
		display: flex;
		align-items: center;
		min-block-size: var(--dx-tap);
		padding-block-start: 18px;
	}
	.back {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		font-size: 14px;
	}
	.back :global(svg) {
		inline-size: 16px;
		block-size: 16px;
	}
	.gone {
		display: grid;
		gap: 10px;
		padding-block: 40px;
	}
	/* two short lines: the chips over the title and the line about it, the step and More beside them */
	.hero {
		display: flex;
		flex-wrap: wrap;
		align-items: end;
		gap: 14px 28px;
		padding-block: 6px 24px;
		border-block-end: 1px solid var(--dx-line);
	}
	.words {
		flex: 1 1 320px;
		display: grid;
		justify-items: start;
		gap: 6px;
		min-inline-size: 0;
	}
	.chips {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px;
		margin-block-end: 6px;
	}
	.name {
		margin: 0;
		font-size: 26px;
	}
	.line {
		font-size: 14px;
	}
	.go {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px;
	}
	.sum {
		display: grid;
		justify-items: start;
		gap: 2px;
	}
	.summary {
		font-size: 15.5px;
		line-height: 1.6;
	}
	.summary :global(p) {
		margin: 0;
	}
	.clamp {
		display: -webkit-box;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		-webkit-box-orient: vertical;
		overflow: hidden;
	}
	.more {
		font-size: 12px;
	}
	.why {
		display: grid;
		gap: 4px;
		padding: 12px 14px;
		border: 1px dashed var(--dx-line-3);
		font-size: 14px;
	}
	.why strong {
		font-weight: 600;
	}
	.why :global(svg) {
		vertical-align: -2px;
		margin-inline-end: 6px;
		color: var(--dx-ink-3);
	}
	@container (max-width: 1180px) {
		.screen {
			padding-inline: 28px;
		}
	}
	@container (max-width: 600px) {
		.screen {
			padding: 0 14px 32px;
		}
		.top {
			padding-block-start: 10px;
		}
		.name {
			font-size: 23px;
		}
		.go {
			inline-size: 100%;
		}
		.go > :global(.btn) {
			flex: 1 1 auto;
			justify-content: center;
		}
	}
</style>
