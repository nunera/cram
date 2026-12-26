<script lang="ts">
	import ArrowRight from '@lucide/svelte/icons/arrow-right';
	import FolderIcon from '@lucide/svelte/icons/folder';
	import { comfort } from '#lib/comfort/comfort.svelte.ts';
	import Loader from '#lib/dx/Loader.svelte';
	import Meter from '#lib/dx/Meter.svelte';
	import { live } from '#lib/api/events.svelte.ts';
	import type { Course, Folder } from '#lib/api/bindings.ts';
	import CourseTint from '#lib/components/CourseTint.svelte';
	import { pct } from '#lib/format.ts';
	import FolderName from './FolderName.svelte';
	import { headline, todayLeft } from './headline.ts';

	/**
	 * A folder on Home is a course pane that holds courses: the same band of dither (in the look of its soonest
	 * course), the same pixel-type name with the folder mark before it, the same two cells and the same Ready bar, which
	 * add up what the courses inside say (the soonest exam, the steps left today across all of them, the units
	 * strong of all of them). Click the name to rename it; the rest of the tile opens the folder. A held course
	 * dragged over it is put in.
	 */
	let {
		folder,
		courses,
		target = false,
		onopen,
		onrename
	}: { folder: Folder; courses: Course[]; target?: boolean; onopen: () => void; onrename: (name: string) => unknown } = $props();

	// courses come soonest first, so the first is the one the folder leads with
	const lead = $derived(courses[0]);
	const stores = $derived(courses.map((c) => live.course(c.id)));
	$effect(() => {
		for (const s of stores) {
			s.graph.ensure();
			s.plan.ensure();
		}
	});
	const first = $derived(stores[0]);
	$effect(() => {
		if (!lead.quick && (lead.examAt === null || lead.examAt <= Date.now())) first.quizzes.ensure();
	});
	const head = $derived(headline({ course: lead, plan: first.plan.value, quizzes: first.quizzes.value, now: Date.now(), calm: comfort.calm }));

	// every course's steps today, said as one course says them; unknown until each has its plan
	const lefts = $derived(stores.map((s) => todayLeft(s.plan.value, Date.now())));
	const left = $derived.by(() => {
		if (lefts.some((t) => t === null)) return null;
		const n = lefts.reduce((a, t) => a + (parseInt(t ?? '', 10) || 0), 0);
		return n === 0 ? 'Done for today' : `${n} ${n === 1 ? 'thing' : 'things'}`;
	});
	// readiness over every unit of every course, as one course would say it
	const sums = $derived.by(() => {
		let units = 0;
		let strong = 0;
		let weighted = 0;
		let loaded = 0;
		for (const s of stores) {
			const r = s.graph.value?.readiness;
			if (!r) continue;
			loaded++;
			units += r.unitsTotal;
			strong += r.unitsStrong;
			weighted += r.ready * r.unitsTotal;
		}
		return { units, strong, ready: units ? weighted / units : 0, all: loaded === stores.length };
	});
	const errored = $derived(stores.some((s) => s.graph.error));
	const names = $derived(courses.map((c) => c.title.split(/\s+[—–-]\s+/)[0]).join(', '));
</script>

<div class="wrap" class:target data-drop={`folder:${folder.id}`}>
	<CourseTint course={lead}>
		<div class="pane dx-pane">
			<p class="eyebrow dx-label num">{head.label} · {head.value ?? '…'}</p>
			<header>
				<FolderIcon aria-hidden="true" class="mark" />
				<FolderName name={folder.name} {onrename} />
				<span class="dx-chip count" title={names}>{courses.length} {courses.length === 1 ? 'course' : 'courses'}</span>
				<ArrowRight size={16} aria-hidden="true" />
			</header>
			<p class="subject dx-soft" title={names}>{names}</p>

			<dl>
				<div class="exam-cell">
					<dt class="dx-label">{head.label}</dt>
					<dd class="num" title={head.title}>{#if head.value === null}<Loader kind="breathe" size={12} label="Loading" />{:else}{head.value}{/if}</dd>
				</div>
				<div>
					<dt class="dx-label">Today</dt>
					<dd class="num">{#if left === null}<Loader kind="breathe" size={12} label="Planning" />{:else}{left}{/if}</dd>
				</div>
			</dl>

			<div class="ready">
				<div class="line">
					<span class="dx-label num">{sums.units ? `Ready · ${pct(sums.ready)}` : 'Ready'}</span>
					<span class="dx-label num">
						{#if errored}Couldn’t load{:else if !sums.all}Loading{:else if !sums.units}No units yet{:else}{sums.strong} of {sums.units} {sums.units === 1 ? 'unit' : 'units'} strong{/if}
					</span>
				</div>
				<Meter value={sums.ready} label={sums.units ? `Ready ${pct(sums.ready)}: ${sums.strong} of ${sums.units} units strong` : 'Ready: not loaded yet'} />
			</div>
			{#if target}<p class="hint dx-label">Put it in {folder.name}</p>{/if}
		</div>
	</CourseTint>
	<button type="button" class="hit" aria-label={`Open ${folder.name}, ${courses.length} ${courses.length === 1 ? 'course' : 'courses'}`} onclick={onopen}></button>
</div>

<style>
	.wrap {
		position: relative;
		display: grid;
		min-inline-size: 0;
		transition: translate 160ms var(--dx-ease);
	}
	.pane {
		display: flex;
		flex-direction: column;
		gap: 12px;
		min-inline-size: 0;
		padding: 18px 18px 16px;
		background-color: var(--dx-glass);
		transition: border-color 160ms var(--dx-ease);
	}
	/* the button over the whole tile; the name sits above it so it takes its own clicks */
	.hit {
		position: absolute;
		inset: 0;
		z-index: 1;
		border: 0;
		background: none;
		cursor: pointer;
	}
	.hit:focus-visible {
		outline: 1px solid var(--dx-accent);
		outline-offset: 3px;
	}
	.wrap:hover .pane {
		border-color: var(--dx-line-3);
	}
	.wrap:hover :global(.lucide-arrow-right) {
		color: var(--dx-accent-ink);
		translate: 2px 0;
	}
	.eyebrow {
		display: none;
	}
	header {
		display: flex;
		align-items: center;
		gap: 10px;
		min-inline-size: 0;
		pointer-events: none;
	}
	header > :global(*) {
		pointer-events: none;
	}
	header > :global(.name),
	header > :global(.rename) {
		flex: 1;
		position: relative;
		z-index: 2;
		pointer-events: auto;
		margin-inline-start: 0;
	}
	header > :global(svg) {
		flex: none;
		color: var(--dx-ink-3);
		transition: translate 160ms var(--dx-ease);
	}
	header > :global(.mark) {
		inline-size: 20px;
		block-size: 20px;
		color: var(--dx-accent-ink);
	}
	.count {
		flex: none;
		color: var(--dx-ink-3);
	}
	.subject {
		font-size: 13.5px;
		margin-block-start: -6px;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	dl {
		margin: 4px 0 0;
		display: grid;
		grid-template-columns: minmax(0, 1.6fr) minmax(0, 1fr);
		gap: 12px;
	}
	dl div {
		display: grid;
		gap: 2px;
	}
	dd {
		margin: 0;
		font-size: 13.5px;
		color: var(--dx-ink);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.ready {
		display: grid;
		gap: 6px;
		margin-block-start: auto;
	}
	.line {
		display: flex;
		justify-content: space-between;
		gap: 8px;
	}
	.hint {
		position: absolute;
		inset-inline: 18px;
		inset-block-start: 14px;
		padding: 2px 6px;
		inline-size: fit-content;
		border: 1px solid var(--dx-accent);
		border-radius: var(--dx-r);
		background: var(--dx-pane-solid);
		color: var(--dx-accent-ink);
		pointer-events: none;
	}
	/* a held course is over it: it lifts toward the pointer and its edge takes the accent */
	.wrap.target {
		translate: 0 -3px;
	}
	.wrap.target .pane {
		border-color: var(--dx-accent);
	}
	@media (max-width: 760px) {
		.eyebrow {
			display: block;
			margin-block-end: -6px;
			color: var(--dx-ink-2);
		}
		.exam-cell {
			display: none;
		}
		dl {
			grid-template-columns: minmax(0, 1fr);
		}
	}
</style>
