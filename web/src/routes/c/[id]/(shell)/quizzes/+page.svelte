<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import { page } from '$app/state';
	import Button from '#lib/dx/Button.svelte';
	import Loader from '#lib/dx/Loader.svelte';
	import { live } from '#lib/api/events.svelte.ts';
	import type { Quiz } from '#lib/api/bindings.ts';
	import { newQuiz } from '#lib/actions.ts';
	import { date, pct } from '#lib/format.ts';
	import { quizKindLabel } from '#lib/model.ts';

	const store = $derived(live.course(page.params.id ?? ''));
	const g = $derived(store.graph.value!);
	$effect(() => store.quizzes.ensure());
	const agentOff = $derived(live.agent.value?.available === false);

	const scope = (q: Quiz) => {
		const ids = q.config.unitIds;
		if (!ids.length) return 'Whole course';
		const t = ids.map((id) => g.units.find((u) => u.id === id)?.title ?? 'a removed unit');
		return t.length > 2 ? `${t[0]} and ${t.length - 1} more` : t.join(', ');
	};
	const state = (q: Quiz) =>
		q.status === 'writing'
			? 'Being written'
			: q.status === 'ready'
				? 'Ready to take'
				: q.status === 'inProgress'
					? 'In progress'
					: q.status === 'rewriting'
						? 'Turning into multiple choice'
						: q.status === 'grading'
							? 'Grading the written answers'
							: q.status === 'failed'
								? 'Couldn’t be written'
								: q.passed
									? 'Passed'
									: q.config.kind === 'checkpoint' || q.config.kind === 'placement'
										? 'Not yet'
										: 'Done';
</script>

<section class="page dx-pane">
	<header class="head">
		<div>
			<h1 class="dx-title">Quizzes</h1>
			<p class="dx-soft">Checkpoints unlock what comes next. Practice and mock exams show what an exam would.</p>
		</div>
		<Button variant="secondary" disabled={agentOff} onclick={() => newQuiz(store, 'practice', [])}>{#snippet icon()}<Plus />{/snippet}New quiz</Button>
	</header>

	{#if store.quizzes.error && !store.quizzes.value}
		<div class="dx-error" role="alert"><span>Couldn’t load the quizzes: {store.quizzes.error}</span><button type="button" class="dx-link" onclick={() => store.quizzes.load()}>Try again</button></div>
	{:else if !store.quizzes.value}
		<Loader kind="breathe" size={18} label="Loading quizzes" />
	{:else if !store.quizzes.value.length}
		<div class="empty">
			<p class="dx-soft">No quizzes yet. Open a unit on the map and take its checkpoint, or make a practice quiz on anything.</p>
		</div>
	{:else}
		<ul class="list">
			{#each store.quizzes.value as q (q.id)}
				<li>
					<a class="row" href={`/c/${store.id}/quiz/${q.id}`}>
						<span class="kind dx-chip">{quizKindLabel(q.config.kind)}</span>
						<span class="main">
							<span class="title">{q.title}</span>
							<span class="dx-label">{scope(q)} · {q.config.count} questions · {date(q.createdAt)}</span>
						</span>
						<span class="state" class:pass={q.passed === true}>
							{#if q.status === 'writing' || q.status === 'grading' || q.status === 'rewriting'}<Loader kind="spiral" size={12} label={state(q)} />{/if}
							{state(q)}
						</span>
						<span class="score num">{q.score !== null && (q.status === 'done' || q.status === 'grading') ? pct(q.score) : ''}</span>
					</a>
				</li>
			{/each}
		</ul>
	{/if}
</section>

<style>
	.page {
		position: absolute;
		inset: 0;
		overflow: auto;
		padding: 22px 24px;
		display: grid;
		align-content: start;
		gap: 20px;
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-end;
		justify-content: space-between;
		gap: 12px;
	}
	.head p {
		margin-block-start: 6px;
	}
	.list {
		list-style: none;
		margin: 0;
		padding: 0;
		border: 1px solid var(--dx-line);
	}
	.list li + li {
		border-block-start: 1px solid var(--dx-line);
	}
	.row {
		display: grid;
		grid-template-columns: 110px minmax(0, 1fr) auto 56px;
		align-items: center;
		gap: 14px;
		padding: 12px 14px;
		color: inherit;
		min-block-size: 56px;
	}
	.row:hover {
		background: var(--dx-line);
		text-decoration: none;
	}
	.kind {
		justify-self: start;
	}
	.main {
		display: grid;
		gap: 2px;
		min-inline-size: 0;
	}
	.title {
		color: var(--dx-ink);
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.state {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		font-size: 13px;
		color: var(--dx-ink-2);
	}
	.state.pass {
		color: var(--dx-accent-ink);
	}
	.score {
		text-align: end;
		font-family: var(--dx-sans);
		font-variant-numeric: tabular-nums;
		color: var(--dx-ink);
	}
	@media (max-width: 760px) {
		.page {
			padding: 16px 12px;
		}
		.row {
			grid-template-columns: minmax(0, 1fr) auto;
		}
		.kind {
			grid-column: 1 / -1;
		}
	}
</style>
