<script lang="ts">
	import { comfort } from '#lib/comfort/comfort.svelte.ts';
	import ArrowRight from '@lucide/svelte/icons/arrow-right';
	import FolderInput from '@lucide/svelte/icons/folder-input';
	import FolderOutput from '@lucide/svelte/icons/folder-output';
	import Zap from '@lucide/svelte/icons/zap';
	import { untrack } from 'svelte';
	import CourseDelete from '#lib/components/CourseDelete.svelte';
	import Loader from '#lib/dx/Loader.svelte';
	import Meter from '#lib/dx/Meter.svelte';
	import { live } from '#lib/api/events.svelte.ts';
	import type { Course } from '#lib/api/bindings.ts';
	import { pct } from '#lib/format.ts';
	import { putInFolder, takeOut } from '#lib/components/home/folder-actions.ts';
	import { headline, todayLeft } from '#lib/components/home/headline.ts';

	/**
	 * A course on Home as one of CRAM's panes, a little see-through so the field shows: the course in pixel type with
	 * its subject, what comes next and what's left today, and how ready it is for the exam as a dithered bar. Marks where it
	 * came from, whether it's shared, and whether its share has an update waiting. No count of cards to review: Begin in
	 * the course says what to do, and Home's chips (home/Ask.svelte) and the bell's inbox say what is ready and Continue.
	 * The pane opens the course (a quick cram opens on its tutor chat); a ⋯ in its corner, shown on hover, deletes it
	 * after asking in place. Every pane is the same size: name and subject keep to one line (the whole in a tooltip)
	 * and Ready sits at the bottom. On a phone the headline becomes the eyebrow over the name. The ⋯ also moves the
	 * course between folders (`folderId`: the one it is in), for whoever isn't dragging.
	 */
	let { course, folderId = null }: { course: Course; folderId?: string | null } = $props();

	const moves = $derived([
		...(folderId ? [{ label: 'Take out of folder', icon: FolderOutput, run: () => void takeOut(folderId, course.id) }] : []),
		...(live.folders.value ?? []).filter((f) => f.id !== folderId).map((f) => ({ label: `Move to ${f.name}`, icon: FolderInput, run: () => void putInFolder(f.id, course.id) }))
	]);

	const store = $derived(live.course(course.id));
	$effect(() => {
		store.graph.ensure();
		store.plan.ensure();
	});
	// past the exam (or without one) the headline falls back to the last quiz
	$effect(() => {
		if (!course.quick && (course.examAt === null || course.examAt <= Date.now())) store.quizzes.ensure();
	});
	// an imported course asks its share whether there's a newer revision (the server keeps its answer for a few hours)
	$effect(() => {
		if (course.origin?.shareId) untrack(() => store.checkForUpdate());
	});

	const head = $derived(headline({ course, plan: store.plan.value, quizzes: store.quizzes.value, now: Date.now(), calm: comfort.calm }));

	// every unit on the exam, weighted by exam weight; one not started counts as 0 (cram-core readiness)
	const ready = $derived(store.graph.value?.readiness);
	// how many study steps today still has: a count, never a time
	const left = $derived(todayLeft(store.plan.value, Date.now()));

	const update = $derived(store.update.value?.available ? store.update.value : null);
</script>

<div class="wrap">
	<a class="pane dx-pane" class:quick={course.quick} href={course.quick ? `/c/${course.id}?dock=1` : `/c/${course.id}`}>
		<p class="eyebrow dx-label num">{head.label} · {head.value ?? '…'}</p>
		<header>
			<h2 class="title dx-pixel" title={course.title}>{course.title}</h2>
			{#if course.quick || course.origin || course.share || update}
				<span class="marks">
					{#if update}<span class="dx-chip upd" title={`${course.origin?.author || 'The sharer'} published revision ${update.latest}. Open the course to apply it.`}><span class="dx-dot" aria-hidden="true"></span>update</span>{/if}
					{#if course.quick}<span class="dx-chip" title="A quick cram: one thing gone over with the tutor"><Zap size={11} aria-hidden="true" />quick</span>{/if}
					{#if course.origin}<span class="dx-chip" title={course.origin.shareId ? 'Added from a share link' : 'Added from a .cram file'}>{course.origin.author ? `from ${course.origin.author}` : 'imported'}</span>{/if}
					{#if course.share}<span class="dx-chip" title={`Published as a link, revision ${course.share.revision}`}>shared</span>{/if}
				</span>
			{/if}
			<ArrowRight size={16} aria-hidden="true" />
		</header>
		<p class="subject dx-soft" title={course.subject || undefined}>{course.subject || (course.quick ? 'One thing with the tutor' : 'No subject yet')}</p>

		<dl>
			<div class="exam-cell">
				<dt class="dx-label">{head.label}</dt>
				<dd class="num" title={head.title}>{#if head.value === null}<Loader kind="breathe" size={12} label="Loading" />{:else}{head.value}{/if}</dd>
			</div>
			<div>
				<dt class="dx-label">Today</dt>
				<dd class="num">
					{#if left === null}{#if store.plan.error}—{:else}<Loader kind="breathe" size={12} label="Planning" />{/if}{:else}{left}{/if}
				</dd>
			</div>
		</dl>

		<div class="ready">
			<div class="line">
				<span class="dx-label num">{ready?.unitsTotal ? `Ready · ${pct(ready.ready)}` : 'Ready'}</span>
				<span class="dx-label num">
					{#if store.graph.error}Couldn’t load this course{:else if !ready}Loading{:else if !ready.unitsTotal}No units yet{:else}{ready.unitsStrong} of {ready.unitsTotal} {ready.unitsTotal === 1 ? 'unit' : 'units'} strong{/if}
				</span>
			</div>
			<Meter value={ready?.ready ?? 0} label={ready ? `Ready ${pct(ready.ready)}: ${ready.unitsStrong} of ${ready.unitsTotal} units strong` : 'Ready: not loaded yet'} />
		</div>
	</a>
	<CourseDelete {course} cover extra={moves} />
</div>

<style>
	/* every pane on Home the same size whatever its words: one line each for name and subject, the pane filling its
	 * grid cell, and Ready pinned to the bottom so the meters line up across a row */
	.wrap {
		position: relative;
		display: grid;
		min-inline-size: 0;
	}
	/* the ⋯ stays out of the way until the pane is pointed at or focused; on touch it always shows */
	.wrap > :global(.more) {
		opacity: 0;
		transition: opacity 140ms var(--dx-ease);
	}
	.wrap:hover > :global(.more),
	.wrap:focus-within > :global(.more) {
		opacity: 1;
	}
	@media (hover: none) {
		.wrap > :global(.more) {
			opacity: 1;
		}
	}
	/* a pane, a little see-through so the dotted field shows */
	.pane {
		display: flex;
		flex-direction: column;
		gap: 12px;
		min-inline-size: 0;
		padding: 18px 18px 16px;
		background-color: var(--dx-glass);
		color: inherit;
		text-decoration: none;
		transition: border-color 160ms var(--dx-ease);
	}
	.pane:hover {
		border-color: var(--dx-line-3);
		text-decoration: none;
	}
	.pane:hover :global(.lucide-arrow-right) {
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
		/* room for the ⋯ in the corner */
		padding-inline-end: 30px;
	}
	header > :global(svg) {
		flex: none;
		color: var(--dx-ink-3);
		transition: translate 160ms var(--dx-ease);
	}
	.title {
		flex: 1;
		min-inline-size: 0;
		font-size: 24px;
		line-height: 1.1;
		color: var(--dx-ink);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.marks {
		display: flex;
		gap: 4px;
		min-inline-size: 0;
	}
	.marks .dx-chip {
		max-inline-size: 16ch;
		overflow: hidden;
		text-overflow: ellipsis;
		color: var(--dx-ink-3);
	}
	.marks .upd {
		--tone: var(--dx-accent-ink);
		color: var(--dx-accent-ink);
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
	@media (max-width: 760px) {
		/* on a phone the exam line is the eyebrow over the name; the cell for it goes */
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
