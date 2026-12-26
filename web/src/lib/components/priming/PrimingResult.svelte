<script lang="ts">
	import BadgeCheck from '@lucide/svelte/icons/badge-check';
	import Undo2 from '@lucide/svelte/icons/undo-2';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Button from '#lib/dx/Button.svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import Markdown from '#lib/components/Markdown.svelte';
	import PrimingSort from './PrimingSort.svelte';
	import { api } from '#lib/api/client.ts';
	import { message, type CourseStore } from '#lib/api/events.svelte.ts';
	import type { Familiarity, PrimingResult } from '#lib/api/bindings.ts';
	import { topoOrder } from '#lib/model.ts';
	import { LEVEL_WORD, levelNow, planLine, readyLine } from '#lib/priming.ts';
	import { ui } from '#lib/ui.svelte.ts';

	/**
	 * What a finished session found: how the units sorted (live, so a level changed here or on the map counts), the
	 * plan change in one line, the mastered units it put back to learn, the answers the learner was sure of and missed,
	 * the units to change by hand, and the way on to the plan.
	 */
	let { store, result, onplan, onclose }: { store: CourseStore; result: PrimingResult; onplan: () => void; onclose: () => void } = $props();

	const g = $derived(store.graph.value!);
	const scope = $derived(new Set(result.session.unitIds));
	const units = $derived(
		topoOrder(g.units, g.prereqs)
			.filter((id) => scope.has(id))
			.map((id) => g.units.find((u) => u.id === id)!)
	);
	const levels = $derived(new Map(units.map((u) => [u.id, levelNow(u)])));
	const counts = $derived.by(() => {
		const c: Record<Familiarity, number> = { known: 0, partial: 0, new: 0 };
		let prove = 0;
		for (const u of units) {
			c[levelNow(u)]++;
			if (!u.testedOut && u.masteredAt === null && u.prior?.level === 'known') prove++;
		}
		return { ...c, prove };
	});
	const proveDay = $derived.by(() => {
		const days = store.plan.value?.days ?? [];
		const at = days.findIndex((d) => d.items.some((i) => i.kind === 'proveIt' && !i.done));
		return at === 0 ? 'today' : at === 1 ? 'tomorrow' : null;
	});
	const ready = $derived(readyLine(result.readyBefore, result.readyAfter));
	const title = (id: string) => g.units.find((u) => u.id === id)?.title ?? 'A unit';
	const back = $derived(result.back.filter((id) => levels.has(id) && levels.get(id) !== 'known'));

	let changing = $state(false);
	async function rate(unitId: string, level: Familiarity) {
		try {
			const u = await api.patchPrior(unitId, { level });
			const i = g.units.findIndex((x) => x.id === u.id);
			if (i >= 0) g.units[i] = u;
		} catch (err) {
			ui.say(`Couldn’t change it: ${message(err)}`);
		}
	}
</script>

<div class="result" in:dissolve={{ duration: 240 }}>
	<ul class="counts" aria-label="How the units sorted">
		{#each ['known', 'partial', 'new'] as const as l (l)}
			<li class={l}>
				<span class="n num">{counts[l]}</span>
				<span class="dx-label">{LEVEL_WORD[l].toLowerCase()}</span>
			</li>
		{/each}
	</ul>

	<div class="plan">
		<p class="num"><strong>{planLine(result.session.planMinutesBefore, result.session.planMinutesNow, true)}.</strong>{#if ready}&nbsp;{ready}{/if}</p>
	</div>

	{#if back.length}
		<p class="prove">
			<Undo2 size={16} aria-hidden="true" />
			<span>
				Back on your map to learn: <strong>{back.map(title).join(', ')}</strong>. You had mastered {back.length === 1 ? 'it' : 'them'}; this time {back.length === 1 ? 'it wasn’t' : 'they weren’t'} all there.
			</span>
		</p>
	{/if}

	{#if counts.prove}
		<p class="prove">
			<BadgeCheck size={16} aria-hidden="true" />
			<span>
				Prove it is on your plan{proveDay ? ` for ${proveDay}` : ''}: a short quiz on the {counts.prove === 1 ? 'unit' : `${counts.prove} units`} you know. Pass it and
				{counts.prove === 1 ? 'it counts' : 'they count'} as mastered.
			</span>
		</p>
	{/if}

	{#if result.confidentMisses.length}
		<section class="misses" aria-labelledby="misses-title">
			<h3 id="misses-title">You were sure about these and they were off</h3>
			<p class="dx-hint">Worth a look now: a confident mistake fixed right away tends to stay fixed. The tutor starts here too.</p>
			<ol>
				{#each result.confidentMisses as m, i (i)}
					<li>
						<span class="dx-label">{title(m.unitId)}</span>
						<div class="prompt"><Markdown text={m.prompt} /></div>
						<dl>
							<div class="said"><dt class="dx-label">You said</dt><dd><Markdown text={m.response || 'nothing'} inline /></dd></div>
							<div class="answer"><dt class="dx-label">Answer</dt><dd><Markdown text={m.answer} inline /></dd></div>
						</dl>
						{#if m.explanation}<div class="why"><Markdown text={m.explanation} /></div>{/if}
					</li>
				{/each}
			</ol>
		</section>
	{/if}

	<section class="change">
		<button type="button" class="toggle" aria-expanded={changing} onclick={() => (changing = !changing)}>
			<span>Change a unit’s level</span>
			<ChevronDown size={18} aria-hidden="true" />
		</button>
		{#if changing}
			<div class="units" transition:dissolve={{ duration: 160 }}>
				<p class="dx-hint">The plan follows. You can also change one later from its card on the map.</p>
				<PrimingSort {units} {levels} onrate={rate} brief />
			</div>
		{/if}
	</section>

	<div class="row">
		<Button variant="primary" onclick={onplan}>Go to my plan</Button>
		<Button variant="quiet" onclick={onclose}>Done</Button>
	</div>
</div>

<style>
	.result {
		display: grid;
		gap: 26px;
		min-inline-size: 0;
	}
	.counts {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		grid-template-columns: repeat(3, 1fr);
		gap: 8px;
	}
	.counts li {
		display: grid;
		gap: 6px;
		padding: 18px 20px;
		border: 1px solid var(--dx-line-2);
		background: var(--dx-sunk);
	}
	.counts .known {
		border-color: var(--dx-accent);
	}
	.counts .partial {
		border-color: var(--dx-a3);
	}
	.n {
		font: 400 clamp(34px, 4vw, 48px) / 1 var(--dx-pixel);
		font-variant-numeric: tabular-nums;
	}
	.known .n {
		color: var(--dx-accent-ink);
	}
	.partial .n {
		color: var(--dx-a3);
	}
	.plan {
		font-size: clamp(17px, 1.6vw, 20px);
		line-height: 1.45;
	}
	.plan strong {
		font-weight: 600;
	}
	.prove {
		display: flex;
		gap: 12px;
		align-items: flex-start;
		padding: 14px 16px;
		border: 1px dashed var(--dx-accent);
		font-size: 15.5px;
		line-height: 1.5;
		color: var(--dx-ink-2);
	}
	.prove :global(svg) {
		flex: none;
		margin-block-start: 3px;
		color: var(--dx-accent-ink);
	}
	.misses {
		display: grid;
		gap: 10px;
		min-inline-size: 0;
	}
	h3 {
		font-size: 19px;
		font-weight: 600;
	}
	ol {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: 8px;
	}
	ol li {
		display: grid;
		gap: 10px;
		min-inline-size: 0;
		padding: 16px 18px;
		border: 1px solid var(--dx-line-2);
		background: var(--dx-pane-solid);
	}
	.prompt {
		font-size: 17px;
		line-height: 1.5;
	}
	.prompt,
	dd,
	.why {
		min-inline-size: 0;
		overflow-wrap: anywhere;
	}
	.prompt :global(.katex-display),
	.why :global(.katex-display) {
		overflow-x: auto;
		overflow-y: hidden;
	}
	dl {
		margin: 0;
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 10px;
	}
	dl div {
		display: grid;
		gap: 4px;
		min-inline-size: 0;
	}
	dd {
		margin: 0;
		font-size: 16px;
	}
	.said dd {
		color: var(--dx-wrong-ink);
		text-decoration: line-through;
		text-decoration-color: var(--dx-wrong);
	}
	.answer dd {
		color: var(--dx-right-ink);
	}
	.why {
		font-size: 15px;
		line-height: 1.55;
		color: var(--dx-ink-2);
		padding-block-start: 10px;
		border-block-start: 1px solid var(--dx-line);
	}
	.change {
		display: grid;
		gap: 10px;
		border-block-start: 1px solid var(--dx-line);
		padding-block-start: 14px;
	}
	.toggle {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		justify-self: start;
		min-block-size: var(--dx-tap);
		padding: 0;
		border: 0;
		background: none;
		font: 500 16px / 1.2 var(--dx-sans);
		color: var(--dx-ink-2);
		cursor: pointer;
	}
	.toggle:hover {
		color: var(--dx-ink);
	}
	.toggle :global(svg) {
		transition: transform 160ms var(--dx-ease);
	}
	.toggle[aria-expanded='true'] :global(svg) {
		transform: rotate(180deg);
	}
	.units {
		display: grid;
		gap: 10px;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: 10px;
	}
	@media (max-width: 760px) {
		.counts li {
			padding: 12px;
		}
		dl {
			grid-template-columns: 1fr;
		}
	}
</style>
