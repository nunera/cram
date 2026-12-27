<script lang="ts">
	import { tick, untrack } from 'svelte';
	import ArrowDown from '@lucide/svelte/icons/arrow-down';
	import Wrench from '@lucide/svelte/icons/wrench';
	import CircleAlert from '@lucide/svelte/icons/circle-alert';
	import GitBranch from '@lucide/svelte/icons/git-branch';
	import CornerUpLeft from '@lucide/svelte/icons/corner-up-left';
	import SquarePlus from '@lucide/svelte/icons/square-plus';
	import MessageSquarePlus from '@lucide/svelte/icons/message-square-plus';
	import Quote from '@lucide/svelte/icons/quote';
	import Loader from '#lib/dx/Loader.svelte';
	import Orbit from '#lib/dx/Orbit.svelte';
	import Sheet from '#lib/dx/Sheet.svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import Markdown from '#lib/components/Markdown.svelte';
	import CardEditor from '#lib/components/CardEditor.svelte';
	import { studies } from '#lib/options.ts';
	import { passage } from '#lib/passage.ts';
	import WidgetCard from './WidgetCard.svelte';
	import LessonCard from './LessonCard.svelte';
	import LessonPlan from './LessonPlan.svelte';
	import Composer from './Composer.svelte';
	import Passage from './Passage.svelte';
	import MessagePictures from './MessagePictures.svelte';
	import { ChatSession } from './chat-session.svelte.ts';
	import StyleChip from './StyleChip.svelte';
	import JustTellMe from './JustTellMe.svelte';
	import RoleButton from './RoleButton.svelte';
	import Attached from './Attached.svelte';
	import { draftFor, rolePick, withRole } from './new-chat.ts';
	import { lastQuestion } from './question.ts';
	import { pinnedCard } from './pin.ts';
	import Button from '#lib/dx/Button.svelte';
	import { chooseNext, nextStep } from '#lib/actions.ts';
	import { api } from '#lib/api/client.ts';
	import { message, type CourseStore } from '#lib/api/events.svelte.ts';
	import type { Chat, ChatMessage, ChatPatch, ChatRole, Widget } from '#lib/api/bindings.ts';
	import { time } from '#lib/format.ts';
	import { ROLE_HUE, ROLE_LABEL } from '#lib/model.ts';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import { activityRuns, quizLink } from './activity.ts';
	import { hueAccent } from '#lib/dx/palettes.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { unitHref } from '#lib/components/unit/unit.ts';
	import ReadAloud from '#lib/components/comfort/ReadAloud.svelte';
	import { comfort } from '#lib/comfort/comfort.svelte.ts';

	/**
	 * One chat in a dock tab, as a centred reading column with the input pinned at the foot: agent text unboxed, the
	 * learner's in a bubble of the chat colour, tool activity as single muted lines, inline questions as cards, lesson
	 * steps as cards under the lesson plan pinned on top, streaming text with a loader, Stop. The newest question, while
	 * it waits for an answer, ends the chat, just above the box (`pin.ts`), and goes back in its place once answered or
	 * superseded; scrolled up to read, Back to the question returns to it. Selecting text in a
	 * message offers "New chat from this" (a branch at that message holding the passage, opened in a new tab with the
	 * cursor in its box; nothing runs until the learner asks), "Quote" (into this chat's input) and "Make a card".
	 * The role chip on top is a button: before the first message it switches the role (and units attach and detach
	 * beside it); after, it opens a new chat of another role on the same units.
	 */
	let { store, chat }: { store: CourseStore; chat: Chat } = $props();
	/** each agent message's text, for Read it to me */
	const bodies: Record<string, HTMLElement> = {};

	const session = new ChatSession(
		() => store,
		() => chat
	);
	const parent = $derived(chat.parentId ? store.chats.find((c) => c.id === chat.parentId) : undefined);
	const branches = $derived(store.chats.filter((c) => c.parentId === chat.id));
	/** activity lines in a row fold into one line; `opened` holds the runs opened by a click (by their first line) */
	const runs = $derived(activityRuns(session.log));
	let opened = $state(new Set<string>());
	/** while it works, what it is doing: the latest activity line since your last message */
	const step = $derived.by(() => {
		for (let i = session.log.length - 1; i >= 0; i--) {
			const m = session.log[i];
			if (m.author === 'learner') return null;
			if (m.author === 'system' && m.tool) return m.tool.summary;
		}
		return null;
	});
	const units = $derived(chat.unitIds.map((id) => store.graph.value?.units.find((u) => u.id === id)).filter((u) => u !== undefined));
	const tutor = $derived(chat.role === 'tutor');
	/** the tutor's latest message, when it waits on a question: a plain one ends in "?", an open widget card (lesson steps carry their own choices) */
	const latest = $derived(tutor && !session.working ? session.log.findLast((m) => m.author !== 'system') : undefined);
	const askText = $derived(latest && !latest.widget && !latest.lesson && lastQuestion(session.log) === latest.id ? latest.id : null);
	const askWidget = $derived(latest?.author === 'agent' && latest.widget && !latest.widget.reply ? latest.widget.id : null);
	const pin = $derived.by(() => {
		const id = pinnedCard(session.log);
		return id ? session.log.find((m) => m.id === id) : undefined;
	});

	let scroller = $state<HTMLElement>();
	let composer = $state<HTMLTextAreaElement>();
	/** the open question, at the end of the chat */
	let waiting = $state<HTMLElement>();
	/** the lesson plan, which stays over the top of the chat; scrolling up to read folds it to its line */
	let planOpen = $state(false);
	let planHeight = $state(0);
	/** at the end of the chat, or with the question waiting there still in view; not once the learner scrolled up to read */
	let atEnd = $state(true);

	let lastTop = 0;

	/** To the end; to the start of the question waiting there when it is taller than the chat. */
	function toEnd() {
		if (!scroller) return;
		if (waiting) scroller.scrollTop += waiting.getBoundingClientRect().top - scroller.getBoundingClientRect().top - planHeight - 8;
		else scroller.scrollTop = scroller.scrollHeight;
	}
	function scrolled() {
		if (!scroller) return;
		const below = scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight;
		atEnd = below < Math.max(40, (waiting?.offsetHeight ?? 0) - 60);
		if (scroller.scrollTop < lastTop) planOpen = false;
		lastTop = scroller.scrollTop;
	}
	// keep to the end while new words arrive, unless the learner scrolled up to read
	$effect(() => {
		void session.messages.length;
		void session.streaming.map((m) => m.text.length).join();
		void pin;
		if (untrack(() => atEnd)) requestAnimationFrame(() => requestAnimationFrame(toEnd));
	});
	// "New chat from this", `/` and anything opened with `focus`: the cursor goes in this chat's box
	$effect(() => {
		if (ui.dock.focusTab !== chat.id || !composer) return;
		composer.focus();
		ui.dock.focusTab = null;
	});

	// ── selection → new chat / quote / card ──
	type Sel = { text: string; messageId: string; x: number; y: number };
	let sel = $state<Sel | null>(null);
	let splitting = $state(false);
	let carding = $state<string | null>(null);

	function readSelection() {
		const s = getSelection();
		if (!s || s.isCollapsed || !scroller) {
			sel = null;
			return;
		}
		const t = passage(s.getRangeAt(0));
		const a = s.anchorNode?.parentElement?.closest<HTMLElement>('[data-mid]');
		const b = s.focusNode?.parentElement?.closest<HTMLElement>('[data-mid]');
		if (!t || !a || a !== b || !scroller.contains(a)) {
			sel = null;
			return;
		}
		const r = s.getRangeAt(0).getBoundingClientRect();
		sel = { text: t, messageId: a.dataset.mid ?? '', x: Math.min(innerWidth - 340, Math.max(8, r.left + r.width / 2 - 165)), y: Math.max(8, r.top - 50) };
	}

	/** A new chat (a branch of this one at that message) holding the selection, in a new tab; the learner asks first. */
	async function newChatFrom(s: Sel) {
		if (splitting) return;
		splitting = true;
		sel = null;
		getSelection()?.removeAllRanges();
		try {
			const c = await api.branch(chat.id, { messageId: s.messageId, excerpt: s.text, message: '' });
			store.upsertChat(c);
			ui.dock.open({ courseId: store.id, chatId: c.id, focus: true });
		} catch (err) {
			ui.say(`Couldn’t start a new chat from that: ${message(err)}`);
		} finally {
			splitting = false;
		}
	}

	/** The selection as a Markdown quote at the end of this chat's input, ready for the question about it. */
	async function quote(s: Sel) {
		sel = null;
		getSelection()?.removeAllRanges();
		const q = s.text
			.split('\n')
			.map((l) => `> ${l}`)
			.join('\n');
		session.text = `${session.text.trim() ? `${session.text.trimEnd()}\n\n` : ''}${q}\n\n`;
		await tick();
		composer?.focus();
		composer?.setSelectionRange(session.text.length, session.text.length);
	}

	const branchesAt = (m: ChatMessage) => branches.filter((b) => b.branchMessageId === m.id);

	async function patch(body: ChatPatch) {
		try {
			store.upsertChat(await api.patchChat(chat.id, body));
		} catch (err) {
			ui.say(`Couldn’t change the chat: ${message(err)}`);
		}
	}
	function pickRole(r: ChatRole) {
		const how = rolePick(chat.role, r, session.empty);
		if (how === 'switch') void patch({ role: r, unitIds: withRole(chat, r).unitIds });
		else if (how === 'new') ui.dock.open({ courseId: store.id, draft: draftFor(chat.unitIds, r), focus: true });
	}
</script>

<svelte:document onselectionchange={() => sel && !getSelection()?.toString() && (sel = null)} />

{#snippet question(w: Widget)}
	{#key w.id}<WidgetCard widget={w} rung={session.rungs.get(w.id)} tellChat={w.id === askWidget ? chat.id : undefined} />{/key}
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section
	class="chat"
	style:--role={hueAccent(ROLE_HUE[chat.role])}
	aria-label={`${ROLE_LABEL[chat.role]} chat: ${chat.title}`}
	ondragover={(e) => session.dragOver(e)}
	ondragleave={(e) => session.dragLeave(e)}
	ondrop={(e) => session.drop(e)}
>
	<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
	<div
		class="log"
		bind:this={scroller}
		onscroll={scrolled}
		onpointerup={() => setTimeout(readSelection, 0)}
		onkeyup={(e) => e.shiftKey && readSelection()}
		role="log"
		aria-live="polite"
		aria-relevant="additions"
		tabindex="-1"
	>
		<header class="head">
			<p class="meta">
				<RoleButton role={chat.role} empty={session.empty} onpick={pickRole} />
				{#if session.empty}
					<Attached {store} role={chat.role} unitIds={chat.unitIds} onchange={(unitIds) => void patch({ unitIds })} />
				{:else}
					{#each units as u (u.id)}<a class="dx-label unit" href={unitHref(store.id, u.id)}>{u.title}</a>{/each}
				{/if}
				{#if tutor}<span class="mode"><StyleChip {chat} {store} /></span>{/if}
			</p>
			{#if chat.excerpt}
				<Passage text={chat.excerpt}>
					{#if parent}<button type="button" class="src dx-link" onclick={() => ui.dock.show(store.id, parent.id)}><CornerUpLeft size={12} aria-hidden="true" /> from {parent.title}</button>{/if}
				</Passage>
			{:else if parent}
				<button type="button" class="src dx-link" onclick={() => ui.dock.show(store.id, parent.id)}><CornerUpLeft size={12} aria-hidden="true" /> from {parent.title}</button>
			{/if}
		</header>
		{#if session.outline}<div class="pinned" bind:offsetHeight={planHeight}><LessonPlan outline={session.outline} bind:open={planOpen} /></div>{/if}

		{#if session.res.error && !session.res.value}
			<div class="dx-error" role="alert"><span>Couldn’t load this chat: {session.res.error}</span><button type="button" class="dx-link" onclick={() => session.res.load()}>Try again</button></div>
		{:else if !session.res.value}
			<div class="wait"><Loader kind="breathe" size={16} label="Loading the chat" /></div>
		{/if}
		{#each session.log as m (m.id)}
			<article class="msg {m.author}" class:folded={runs.get(m.id) && runs.get(m.id)?.head !== m.id && !opened.has(runs.get(m.id)?.head ?? '')} data-mid={m.id} in:dissolve={{ duration: 200 }}>
				{#if m.author === 'system' && runs.get(m.id)?.head === m.id}
					<button type="button" class="tool fold" aria-expanded={opened.has(m.id)} onclick={() => (opened = opened.has(m.id) ? new Set([...opened].filter((h) => h !== m.id)) : new Set([...opened, m.id]))}>
						<ChevronRight size={12} aria-hidden="true" class="caret" />
						<span>{runs.get(m.id)?.size} steps</span>
					</button>
				{/if}
				{#if m.author === 'system' && runs.has(m.id) && !opened.has(runs.get(m.id)?.head ?? '')}
					<!-- folded into its run's line -->
				{:else if m.author === 'system' && quizLink(m.text)}
					{@const q = quizLink(m.text)!}
					<a class="quiz-tile" href={q.href}>
						<span class="tt">{q.title}</span>
						<span class="ts">A quiz the chat made</span>
						<span class="tg">Start ›</span>
					</a>
				{:else if m.author === 'system'}
					<p class="tool" class:bad={m.tool ? !m.tool.ok : false}>
						{#if !m.tool || m.tool.ok}<Wrench size={12} aria-hidden="true" />{:else}<CircleAlert size={12} aria-hidden="true" />{/if}
						<span>{#if m.tool}{m.tool.summary}{/if}{#if m.text}{m.tool ? ' · ' : ''}<Markdown text={m.text} inline />{/if}</span>
						<time class="dx-label" datetime={new Date(m.at).toISOString()}>{time(m.at)}</time>
					</p>
				{:else if m.author === 'learner'}
					{#if m.images?.length}<MessagePictures chatId={chat.id} images={m.images} />{/if}
					{#if m.text.trim()}<div class="you"><Markdown text={m.text} /></div>{/if}
				{:else if m.text}
					<div class="agent" bind:this={bodies[m.id]}><Markdown text={m.text} /></div>
					{#if comfort.readAloud}<ReadAloud id={m.id} target={() => bodies[m.id]} />{/if}
				{/if}
				{#if m.lesson}<LessonCard lesson={m.lesson} live={m.lesson.id === session.liveLesson} total={session.outline?.steps.length ?? 0} onwhy={() => session.whyBranch(m)} />{/if}
				{#if m.widget && m !== pin}{@render question(m.widget)}{/if}
				{#if m.id === askText}<JustTellMe chatId={chat.id} />{/if}
				{#each branchesAt(m) as b (b.id)}
					<button type="button" class="branch-chip dx-chip" onclick={() => ui.dock.show(store.id, b.id)}><GitBranch size={12} aria-hidden="true" /> {b.title}</button>
				{/each}
			</article>
		{/each}
		{#each session.streaming as s (s.id)}
			<article class="msg agent" data-mid={s.id}>
				<div class="agent"><Markdown text={s.text} /></div>
			</article>
		{/each}
		{#if session.working}
			<p class="working"><Orbit size={18} label="The agent is working" /> <span class="dx-label">{step ?? 'Thinking'}</span></p>
		{:else if chat.status === 'asking' && !pin}
			<p class="working dx-label">{session.lessonWaits ? 'Waiting for you above: pick how to go on, or write to the tutor' : 'Waiting for your answer above'}</p>
		{:else if chat.status === 'error'}
			<div class="dx-error" role="alert"><span>The agent stopped: {chat.error || 'no reason given'}. Send a message to pick up where it left off.</span></div>
		{/if}
		{#if session.finished}
			{@const next = nextStep(store, chat.id)}
			<section class="whats-next dx-pane" aria-label="Lesson finished" in:dissolve={{ duration: 200 }}>
				<p class="dx-label">Lesson finished</p>
				<div class="next-row">
					{#if next && !next.chooser}<Button variant="primary" onclick={next.run}>{next.label}</Button>{/if}
					<button type="button" class="dx-link" onclick={() => void chooseNext(store.id)}>{next && !next.chooser ? 'Something else' : 'Choose what’s next'}</button>
				</div>
			</section>
		{/if}
		{#if pin?.widget}<div class="pin" bind:this={waiting} aria-label="Waiting for your answer" role="region">{@render question(pin.widget)}</div>{/if}
	</div>

	{#if pin?.widget && !atEnd}<button type="button" class="back dx-dith" onclick={toEnd}><ArrowDown size={14} aria-hidden="true" /> Back to the question</button>{/if}
	<Composer {session} bind:el={composer} onsent={() => (atEnd = true)} />
</section>

{#if sel}
	{@const s = sel}
	<div class="selbar dx-pane dx-raised" style:left={`${s.x}px`} style:top={`${s.y}px`} role="toolbar" aria-label="Selection" transition:dissolve={{ duration: 120 }}>
		<button type="button" class="new" onpointerdown={(e) => e.preventDefault()} onclick={() => newChatFrom(s)} disabled={splitting}><MessageSquarePlus size={14} aria-hidden="true" /> New chat from this</button>
		<button type="button" onpointerdown={(e) => e.preventDefault()} onclick={() => quote(s)} disabled={session.locked}><Quote size={14} aria-hidden="true" /> Quote</button>
		{#if store.graph.value && studies(store.graph.value.course).flashcards}
			<button
				type="button"
				onpointerdown={(e) => e.preventDefault()}
				onclick={() => {
					carding = s.text;
					sel = null;
				}}><SquarePlus size={14} aria-hidden="true" /> Make a card</button
			>
		{/if}
	</div>
{/if}

{#if carding !== null}
	<Sheet title="Make a card" about="From the selected text. Edit it into a question you’d want to be asked." onclose={() => (carding = null)} width={760}>
		<CardEditor {store} unitId={chat.unitIds[0]} back={carding} onsaved={() => (carding = null)} oncancel={() => (carding = null)} />
	</Sheet>
{/if}

<style>
	.chat {
		--col: 1180px;
		--top: 28px;
		/* a wide column: text and tables use most of a full-screen dock; side padding grows past it */
		--side: max(16px, calc((100% - var(--col)) / 2));
		display: grid;
		grid-template-rows: minmax(0, 1fr) auto;
		grid-template-columns: minmax(0, 1fr);
		min-block-size: 0;
		block-size: 100%;
	}
	.pin > :global(*) {
		margin: 0;
		background: var(--dx-pane-2);
	}
	/* over the foot of the log */
	.back {
		grid-area: 1 / 1;
		place-self: end center;
		z-index: 2;
		display: inline-flex;
		align-items: center;
		gap: 6px;
		block-size: 32px;
		margin-block-end: 10px;
		padding: 0 12px;
		border: 1px solid var(--dx-line-3);
		border-radius: var(--dx-r);
		background-color: var(--dx-pane-2);
		color: var(--dx-ink);
		font: 400 12px / 1 var(--dx-mono);
		cursor: pointer;
	}
	.log {
		grid-area: 1 / 1;
		overflow: auto;
		padding: var(--top) var(--side) 12px;
		display: flex;
		flex-direction: column;
		gap: 20px;
		outline: none;
		font-size: 16px;
		line-height: 1.6;
	}
	.head {
		display: grid;
		gap: 12px;
	}
	.meta {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px 12px;
		margin: 0;
	}
	.unit {
		color: var(--dx-ink-3);
	}
	.mode {
		margin-inline-start: auto;
		font-style: normal;
		line-height: 1;
	}
	.src {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		justify-self: start;
		font-size: 12.5px;
		font-style: normal;
	}
	.pinned {
		position: sticky;
		/* flush with the top of the scrolled area, over its padding */
		inset-block-start: calc(-1 * var(--top));
		z-index: 1;
		background: var(--dx-pane-solid);
		border: 1px solid var(--dx-line);
		border-radius: var(--dx-r);
	}
	.wait {
		display: grid;
		place-items: center;
		padding: 24px;
	}
	.msg {
		display: grid;
		/* wide math scrolls inside its block instead of widening the column */
		grid-template-columns: minmax(0, 1fr);
		gap: 8px;
		/* as tall as last seen while it is skipped (below) */
		contain-intrinsic-block-size: auto 240px;
	}
	/* while the dock's edge is dragged, only the messages in view are laid out and drawn again at each step */
	:global(.dock.dragging) .msg {
		content-visibility: auto;
	}
	/* your side of the chat: a prompt line, a › in the chat colour (Profile → Look) before your words, no bubble */
	.you {
		position: relative;
		padding-inline-start: 20px;
		font-family: var(--dx-mono);
		font-size: 14px;
		color: var(--dx-ink);
	}
	.you::before {
		content: '›';
		position: absolute;
		inset-inline-start: 2px;
		font-weight: 600;
		font-size: 17px;
		line-height: 1.3;
		color: var(--dx-chat);
	}
	.you :global(p:first-child) {
		margin-block-start: 0;
	}
	.you :global(p:last-child) {
		margin-block-end: 0;
	}
	.agent {
		color: var(--dx-ink);
	}
	/* a table in a reply: a card per row, its first cell the card's title; the header row stays as a faint key */
	.agent :global(table),
	.agent :global(tbody) {
		display: grid;
		gap: 6px;
	}
	.agent :global(thead tr) {
		display: flex;
		flex-wrap: wrap;
		gap: 0 12px;
		font: 11px/1.4 var(--dx-mono);
		color: var(--dx-ink-3);
	}
	.agent :global(thead th) {
		border: 0;
		padding: 0;
	}
	.agent :global(tbody tr) {
		display: grid;
		gap: 2px;
		padding: 8px 12px;
		border: 1px solid var(--dx-line-2);
		background: var(--dx-sunk);
	}
	.agent :global(tbody td) {
		border: 0;
		padding: 0;
	}
	.agent :global(tbody td:first-child) {
		font-weight: 650;
	}
	/* display maths numbered down each reply, the number at the right as in a book */
	.agent {
		counter-reset: eq;
	}
	.agent :global(.katex-display) {
		position: relative;
		counter-increment: eq;
		padding-inline-end: 3em;
	}
	.agent :global(.katex-display)::after {
		content: '(' counter(eq) ')';
		position: absolute;
		inset: 50% 0 auto auto;
		translate: 0 -50%;
		font: 12px var(--dx-mono);
		color: var(--dx-ink-3);
	}
	/* a thin rule down the left of each reply, in the role's colour */
	.msg > .agent {
		padding-inline-start: 14px;
		border-inline-start: 2px solid var(--role);
	}
	/* a quiz the chat made: a big tile with Start, a dithered band of the accents along its foot */
	.quiz-tile {
		position: relative;
		isolation: isolate;
		display: grid;
		grid-template-columns: 1fr auto;
		gap: 2px 12px;
		padding: 14px 14px 18px;
		background: var(--dx-pane-2);
		border: 1px solid var(--dx-line-2);
		color: var(--dx-ink);
		text-decoration: none;
	}
	.quiz-tile::after {
		content: '';
		position: absolute;
		z-index: -1;
		inset: 62% 0 0;
		background-image: var(--dx-dot-hover);
		background-size: var(--dx-dot-hover-size);
		image-rendering: pixelated;
		opacity: 0.7;
	}
	.quiz-tile:hover {
		border-color: var(--dx-chat);
	}
	.quiz-tile .tt {
		font: 18px/1.2 var(--dx-pixel);
	}
	.quiz-tile .ts {
		grid-row: 2;
		font: 11.5px/1.4 var(--dx-mono);
		color: var(--dx-ink-2);
	}
	.quiz-tile .tg {
		grid-row: 1 / 3;
		grid-column: 2;
		align-self: center;
		font: 600 13px var(--dx-mono);
		color: var(--dx-chat);
	}
	.msg.folded {
		display: none;
	}
	.fold {
		border: 0;
		padding: 0;
		background: none;
		font: inherit;
		cursor: pointer;
	}
	.fold:hover {
		color: var(--dx-ink);
	}
	.fold :global(.caret) {
		transition: rotate 0.15s var(--dx-ease);
	}
	.fold[aria-expanded='true'] :global(.caret) {
		rotate: 90deg;
	}
	.tool {
		display: flex;
		align-items: center;
		gap: 8px;
		margin: 0;
		font-size: 12.5px;
		line-height: 1.4;
		color: var(--dx-ink-3);
	}
	.tool span {
		flex: 1;
		min-inline-size: 0;
	}
	.tool.bad {
		color: var(--dx-a2);
	}
	.branch-chip {
		justify-self: start;
		color: var(--dx-chat-ink);
	}
	.whats-next {
		display: grid;
		gap: 10px;
		padding: 14px;
	}
	.whats-next > .dx-label {
		margin: 0;
	}
	.next-row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px 14px;
	}
	.working {
		display: flex;
		align-items: center;
		gap: 8px;
		margin: 0;
	}
	/* the selection bar: a square toolbar; New chat from this is the inverted one */
	.selbar {
		position: fixed;
		z-index: 70;
		display: flex;
		padding: 3px;
		gap: 2px;
		border-radius: var(--dx-r);
	}
	.selbar button {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		min-block-size: 32px;
		padding: 0 11px;
		background: none;
		border: 0;
		border-radius: 2px;
		font-family: var(--dx-mono);
		font-size: 12px;
		color: var(--dx-ink);
		white-space: nowrap;
		cursor: pointer;
	}
	.selbar button:hover:not(:disabled) {
		background: var(--dx-dot-hover) left bottom / var(--dx-dot-hover-size) repeat-x;
	}
	.selbar button.new {
		position: relative;
		isolation: isolate;
		background: var(--dx-ink);
		color: var(--dx-ground);
		font-weight: 600;
	}
	.selbar button.new:hover:not(:disabled)::before {
		content: '';
		position: absolute;
		inset: 0;
		z-index: -1;
		background: var(--dx-accent);
		mask: var(--dx-dot-on-mask) left bottom / var(--dx-dot-on-size) repeat-x;
	}
	.selbar button:disabled {
		opacity: 0.5;
		cursor: default;
	}
	@media (pointer: coarse) {
		.selbar button {
			min-block-size: 44px;
		}
	}
	@media (max-width: 760px) {
		.log {
			--top: 16px;
			font-size: 15.5px;
		}
	}
</style>
