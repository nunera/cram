<script lang="ts">
	import { untrack } from 'svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import Loader from '#lib/dx/Loader.svelte';
	import HeardChip from './HeardChip.svelte';
	import MicButton from './MicButton.svelte';
	import Wave from './Wave.svelte';
	import { examWords, type Chip, type Draft } from './draft.svelte.ts';
	import { Speech } from '#lib/speech/speech.svelte.ts';

	/**
	 * The first step: "Tell omp about this course". Left, the talk pane: the big mic inside the dithered wave,
	 * "Listening… 0:23" and the words arriving live, the newest still grey. Right, "What omp heard": the chips omp
	 * picked out of them (course, subject, exam, minutes a day, topics, worries, material) to tick or fix. Where the
	 * browser can't recognise speech, the mic is recorded and CRAM's server hears it with whisper.cpp
	 * (`#lib/speech/speech.svelte.ts`). Typing works the same (`typing`, switched from New course's foot) and is all there is when
	 * this computer can't hear. On a phone the panes stack and the mic sits under the thumb. omp hears the words when
	 * the learner pauses (a little longer while the mic is on, so a breath doesn't start it).
	 */
	let { draft, typing = $bindable(false), canTalk = $bindable(true) }: { draft: Draft; typing?: boolean; canTalk?: boolean } = $props();

	const speech = new Speech((s) => (draft.transcript = [draft.transcript.trim(), s].filter(Boolean).join(' ')));
	if (!speech.supported) typing = true;
	$effect(() => {
		canTalk = speech.supported && !speech.unavailable;
		if (!canTalk) typing = true;
	});
	// switching to typing stops the mic; the words so far stay
	$effect(() => {
		if (typing) untrack(() => speech.close());
	});
	let editing = $state<string | null>(null);
	let edit = $state('');
	let editDay = $state('');
	let editTime = $state('');
	let fresh = $state<Record<string, boolean>>({});

	$effect(() => () => speech.close());

	// what was said, heard again once the learner pauses
	$effect(() => {
		draft.transcript;
		const t = setTimeout(() => void draft.hear(), speech.listening ? 2000 : 800);
		return () => clearTimeout(t);
	});

	// chips that just arrived get a dither wash (not the ones already there when the step opens)
	let seen: Set<string> | null = null;
	let washing: ReturnType<typeof setTimeout> | undefined;
	$effect(() => {
		const c = draft.chips;
		const now = [...c.main, ...c.topics, ...c.worries, ...c.material].map((x) => x.id);
		const added = seen ? now.filter((id) => !seen!.has(id)) : [];
		seen = new Set(now);
		if (!added.length) return;
		fresh = Object.fromEntries(added.map((id) => [id, true]));
		clearTimeout(washing);
		washing = setTimeout(() => (fresh = {}), 1600);
	});
	$effect(() => () => clearTimeout(washing));

	const chips = $derived(draft.chips);
	const anything = $derived(chips.main.length + chips.topics.length + chips.worries.length + chips.material.length > 0);
	const clock = $derived(`${Math.floor(speech.seconds / 60)}:${String(speech.seconds % 60).padStart(2, '0')}`);
	// the server's hearing knows how loud the mic is; the browser's only that words are arriving
	const energy = $derived(speech.local ? 0.3 + Math.min(0.7, speech.loudness * 8) : speech.arriving ? 0.9 : 0.45);

	function toggle(c: Chip) {
		draft.off[c.id] = c.on;
	}

	function open(c: Chip) {
		editing = c.id;
		edit = c.value;
		if (c.id === 'exam') {
			editDay = draft.fixed.examDay ?? draft.heard?.examDay ?? draft.examDay;
			editTime = draft.fixed.examTime ?? draft.heard?.examTime ?? draft.examTime;
		}
	}

	function save(e?: SubmitEvent) {
		e?.preventDefault();
		const id = editing;
		if (!id) return;
		if (id === 'exam') {
			draft.fixed.examDay = editDay;
			draft.fixed.examTime = editTime;
			draft.fixed.exam = examWords({ examLabel: draft.heard?.examLabel ?? '', examDay: editDay, examTime: editTime });
		} else if (edit.trim()) draft.fixed[id] = edit.trim();
		draft.off[id] = false;
		editing = null;
	}

	function key(e: KeyboardEvent) {
		if (e.key === 'Escape') {
			e.stopPropagation();
			editing = null;
		}
	}
</script>

{#snippet chip(c: Chip, size: 'sm' | 'md' = 'md')}
	{#if editing === c.id}
		<!-- Esc inside the small form drops the fix -->
		<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
		<form class="fix" onsubmit={save} onkeydown={key} transition:dissolve={{ duration: 140 }}>
			{#if c.id === 'exam'}
				<input class="dx-input" type="date" bind:value={editDay} aria-label="Exam day" />
				<input class="dx-input time" type="time" bind:value={editTime} aria-label="Exam time" />
			{:else}
				<!-- svelte-ignore a11y_autofocus -->
				<input class="dx-input" bind:value={edit} aria-label={`Fix ${c.label || 'topic'}`} autofocus />
			{/if}
			<button type="submit" class="dx-link">Done</button>
		</form>
	{:else}
		<HeardChip label={c.label} value={c.value || 'add it'} on={c.on} fresh={fresh[c.id]} {size} ontoggle={() => toggle(c)} onedit={() => open(c)} />
	{/if}
{/snippet}

<!-- a server message with `commands` in it: the commands set as code -->
{#snippet words(text: string)}
	{#each text.split('`') as part, i (i)}{#if i % 2}<code>{part}</code>{:else}{part}{/if}{/each}
{/snippet}

<div class="tell">
	<div class="a">
		<section class="talk dx-pane" class:typing aria-label={typing ? 'Type about the course' : 'Talk about the course'}>
			{#if typing}
				{#if !canTalk && speech.error}
					<p class="why" role="note">{@render words(speech.error)}</p>
				{:else if !speech.supported}
					<p class="why" role="note">This browser can’t use the microphone, so type it.</p>
				{/if}
				<label class="dx-field typed">
					<span class="dx-label">Type it</span>
					<!-- svelte-ignore a11y_autofocus -->
					<textarea
						class="dx-textarea"
						rows="7"
						bind:value={draft.transcript}
						autofocus={canTalk}
						placeholder="MATH 251, Calc III. The final is Dec 18 at 9 am. It covers vectors, partial derivatives and the chain rule. I’m worried about Lagrange multipliers. I can do about 45 minutes a day."
					></textarea>
				</label>
			{:else}
				<div class="stage">
					{#if speech.listening}<div class="wave" transition:dissolve={{ duration: 200 }}><Wave {energy} /></div>{/if}
					<!-- a tap while it gets ready (the model download) cancels -->
					<MicButton size={112} listening={speech.listening || speech.preparing} ontoggle={(on) => (on && !speech.preparing ? speech.start() : speech.stop())} />
				</div>
				<p class="status" aria-live="polite">
					{#if speech.listening}
						<span class="listening"><i class="dot"></i>Listening…<span class="time">{clock}</span></span>
						<span class="dx-faint">Tap to stop</span>
					{:else if speech.status}
						<span class="busy"><Loader kind="pulse" size={12} label="" />{speech.status}</span>
					{:else}
						<span class="dx-faint">{draft.transcript ? 'Tap to add more' : 'Tap to talk'}</span>
					{/if}
				</p>
				{#if draft.transcript || speech.arriving}
					<p class="words">
						{draft.transcript}{#if speech.arriving}
							<span class="arriving"> {speech.arriving}</span>{/if}{#if speech.listening}<i class="caret"></i>{/if}
					</p>
				{/if}
			{/if}
			{#if speech.error && canTalk}<p class="dx-error" role="alert">{@render words(speech.error)}</p>{/if}
		</section>

		<aside class="heard dx-pane" aria-label="What CRAM heard">
			<header>
				<h2 class="h">What CRAM heard</h2>
				{#if draft.hearing}
					<span class="busy dx-label" aria-live="polite"><Loader kind="pulse" size={12} label="" />{anything ? 'Reading it again' : 'Picking out the course, the exam, what worries you'}</span>
				{:else if anything}
					<p class="dx-faint">Untick what’s wrong, tap the pencil to fix it.</p>
				{:else}
					<p class="dx-faint">The course, the exam, the topics and what worries you show up here as you go.</p>
				{/if}
			</header>
			{#if draft.hearError && !draft.hearing}
				<p class="dx-hint" role="alert">CRAM couldn’t pick things out just now. Nothing is lost: your words go to the builder, and the next steps ask for the rest.</p>
			{/if}
			{#if anything}
				<div class="chips" transition:dissolve={{ duration: 180 }}>
					{#each chips.main as c (c.id)}{@render chip(c)}{/each}
					{#if chips.topics.length}
						<div class="group">
							<span class="dx-label">Topics</span>
							<div class="topics">
								{#each chips.topics as c (c.id)}{@render chip(c, 'sm')}{/each}
							</div>
						</div>
					{/if}
					{#each chips.worries as c (c.id)}{@render chip(c)}{/each}
					{#if chips.material.length}
						<div class="group">
							<span class="dx-label">Material you mentioned</span>
							<div class="topics">
								{#each chips.material as c (c.id)}{@render chip(c, 'sm')}{/each}
							</div>
						</div>
					{/if}
				</div>
			{/if}
		</aside>
	</div>
</div>

<style>
	.tell {
		container-type: inline-size;
	}
	.a {
		display: grid;
		gap: 16px;
	}
	/* talk on the left, what CRAM heard on the right */
	@container (min-width: 700px) {
		.a {
			grid-template-columns: minmax(0, 1fr) clamp(280px, 40%, 420px);
			align-items: stretch;
		}
	}
	.talk {
		display: grid;
		align-content: start;
		gap: 18px;
		padding: 12px 32px 28px;
	}
	.talk.typing {
		padding-block-start: 24px;
	}
	.stage {
		position: relative;
		display: grid;
		place-items: center;
		block-size: 250px;
	}
	.wave {
		position: absolute;
		inset: 40px -20px;
		mask: radial-gradient(circle at center, transparent 92px, #000 150px);
		pointer-events: none;
	}
	.status {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 16px;
		margin: 0;
		min-block-size: 22px;
		font-size: 14px;
	}
	.listening {
		display: inline-flex;
		align-items: center;
		gap: 0.55em;
		color: var(--dx-ink-2);
		font-size: 16px;
		font-weight: 500;
	}
	.dot {
		inline-size: 0.55em;
		block-size: 0.55em;
		border-radius: 1px;
		background: var(--dx-accent);
		animation: beat 1.4s steps(2, jump-none) infinite;
	}
	.time {
		font-family: var(--dx-mono);
		color: var(--dx-ink);
		font-variant-numeric: tabular-nums;
	}
	@keyframes beat {
		50% {
			opacity: 0.35;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.dot {
			animation: none;
		}
	}
	.words {
		margin: 6px 0 0;
		font: 400 22px / 1.55 var(--dx-sans);
		letter-spacing: -0.005em;
		text-wrap: pretty;
	}
	.arriving {
		color: var(--dx-ink-3);
	}
	.caret {
		display: inline-block;
		inline-size: 2px;
		block-size: 1.05em;
		margin-inline-start: 3px;
		vertical-align: -0.15em;
		background: var(--dx-accent);
	}
	.why {
		margin: 0;
		padding: 10px 12px;
		border-inline-start: 2px solid var(--dx-accent);
		background: var(--dx-sunk);
		color: var(--dx-ink-2);
		font-size: 13.5px;
		line-height: 1.5;
	}
	.why code,
	.talk .dx-error code {
		font: 400 12.5px / 1 var(--dx-mono);
		color: var(--dx-ink);
		overflow-wrap: anywhere;
	}
	.typed textarea {
		font-size: 16px;
	}
	.heard {
		display: flex;
		flex-direction: column;
		gap: 20px;
		padding: 24px 26px;
	}
	.heard header {
		display: grid;
		gap: 6px;
	}
	.h {
		margin: 0;
		font: 600 18px / 1.2 var(--dx-sans);
	}
	.heard p {
		margin: 0;
		font-size: 14px;
	}
	.busy {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		margin: 0;
		min-block-size: 18px;
		color: var(--dx-ink-2);
	}
	.chips {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 12px;
	}
	.group {
		display: grid;
		justify-items: start;
		gap: 8px;
		inline-size: 100%;
	}
	.topics {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
		margin-inline-start: 17px;
		padding-inline-start: 18px;
		border-inline-start: 1px solid var(--dx-line-2);
	}
	.fix {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		max-inline-size: 100%;
		padding: 4px 6px 4px 4px;
		border: 1px solid var(--dx-accent);
		border-radius: var(--dx-r);
		background: var(--dx-sunk);
	}
	.fix .dx-input {
		inline-size: auto;
		min-inline-size: 0;
		max-inline-size: 260px;
		border-radius: var(--dx-r-sm);
		min-block-size: 30px;
	}
	.fix .time {
		inline-size: 110px;
	}
	/* on a phone the panes stack with the mic last, just above the foot under the thumb, and the words over it */
	@media (max-width: 760px) {
		.tell {
			flex: 1;
		}
		.talk {
			padding: 8px 16px 18px;
		}
		.talk:not(.typing) {
			order: 10;
		}
		.words {
			order: -1;
			font-size: 18px;
		}
		.heard {
			padding: 18px;
		}
		.stage {
			block-size: 170px;
		}
	}
</style>
