<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import X from '@lucide/svelte/icons/x';
	import GitBranch from '@lucide/svelte/icons/git-branch';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import Columns2 from '@lucide/svelte/icons/columns-2';
	import Maximize2 from '@lucide/svelte/icons/maximize-2';
	import { flushSync, untrack } from 'svelte';
	import Button from '#lib/dx/Button.svelte';
	import Orbit from '#lib/dx/Orbit.svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import ChatList from './ChatList.svelte';
	import ChatView from './ChatView.svelte';
	import NewChatView from './NewChatView.svelte';
	import { DOCK_MIN, aim, keepUp, type Room } from './resize.ts';
	import { DOCK_VIEWS, type DockViewDef } from './views.ts';
	import { drafts } from './compose.svelte.ts';
	import { draftFor, type NewChatDraft } from './new-chat.ts';
	import type { CourseStore } from '#lib/api/events.svelte.ts';
	import type { Chat, ChatRole } from '#lib/api/bindings.ts';
	import { perFrame } from '#lib/dx/frame.ts';
	import { NEW_TAB, tabView, type OpenSize } from '#lib/dock.svelte.ts';
	import { ROLE_ABOUT, ROLE_HUE, ROLE_LABEL } from '#lib/model.ts';
	import { hueAccent } from '#lib/dx/palettes.ts';
	import { deleteChats, startChat } from '#lib/actions.ts';
	import { ui } from '#lib/ui.svelte.ts';

	/**
	 * The agent dock: the course's chats (and views such as Find what you know) as tabs over the one showing. It sits
	 * on the right of every course screen at one of four sizes, remembered per course: closed, a side column (drag its
	 * edge to any width), half and half with the screen, or the whole screen. Dragging snaps to half near the middle,
	 * to full near the left and closes near the right edge (resize.ts); the buttons in its bar do each directly. Every chat of
	 * the course is one click away in All chats, where many can be ticked and deleted at once. + opens a new chat at
	 * once (a draft until its first message, NewChatView). On phones it is a full-screen layer. `focus` (Focus mode, a tutor
	 * lesson filling the screen): the bar holds only the lesson's name and Show everything, which calls it.
	 */
	let { store, area, focus }: { store: CourseStore; area?: HTMLElement; focus?: () => void } = $props();

	const d = $derived(ui.dock.at(store.id));
	const chats = $derived(store.chats);
	const byId = $derived(new Map(chats.map((c) => [c.id, c])));
	const views = DOCK_VIEWS as Record<string, DockViewDef | undefined>;

	type Tab = { id: string; chat?: Chat; view?: DockViewDef; draft?: NewChatDraft };
	// tabs of chats that are gone (deleted, or not loaded yet) stay stored but don't show
	const tabs = $derived(
		d.tabs
			.map((id): Tab => {
				if (id === NEW_TAB) return { id, draft: d.draft ?? undefined };
				const v = tabView(id);
				return v ? { id, view: views[v] } : { id, chat: byId.get(id) };
			})
			.filter((t) => t.chat || t.view || t.draft)
	);
	// nothing chosen yet: the chat that needs you (working or asking), else the newest
	const fallback = $derived(
		[...chats].sort((a, b) => Number(b.status === 'working' || b.status === 'asking') - Number(a.status === 'working' || a.status === 'asking') || b.updatedAt - a.updatedAt)[0]
	);
	const shown = $derived(tabs.find((t) => t.id === d.active) ?? tabs.at(-1));

	// the first time a course opens its dock, the chat that needs you becomes a real tab
	$effect(() => {
		const id = store.id;
		if (!d.tabs.length && fallback) untrack(() => ui.dock.show(id, fallback.id));
	});

	/** the bar's width, for what a narrow one leaves out. Not a container query: at every new width of a container WebKit and
	 * Firefox work out styles all over again, and the bar gets one at each step of a drag */
	let barWidth = $state(0);

	// All chats: a panel over the dock
	let listOpen = $state(false);
	let listEl = $state<HTMLElement>();
	$effect(() => {
		if (!listOpen) return;
		listEl?.querySelector<HTMLElement>('[role=treeitem] button')?.focus();
		const away = (e: PointerEvent) => {
			if (!(e.target as HTMLElement).closest('.pick, .list')) listOpen = false;
		};
		addEventListener('pointerdown', away);
		return () => removeEventListener('pointerdown', away);
	});

	function newChat(role?: ChatRole) {
		ui.dock.open({ courseId: store.id, draft: draftFor(ui.selected, role), focus: true });
	}
	/** A new chat goes with its tab, words and all. */
	function closeTab(t: Tab) {
		if (t.draft) drafts.delete(store.id);
		ui.dock.closeTab(store.id, t.id);
	}
	/** The empty dock's Tutor: a tutor on no unit at once, which asks what you want to learn. */
	let teaching = $state(false);
	async function teachMe() {
		teaching = true;
		try {
			await startChat(store, 'tutor', [], '');
		} catch {
			// startChat already said why
		} finally {
			teaching = false;
		}
	}

	// two buttons: half and half, and full screen (over the sidebar too); pressing the one that is on puts the dock
	// back beside the screen. Dragging the edge still picks any width, and closes it near the right.
	const SIZES: { size: OpenSize; label: string; icon: typeof Columns2 }[] = [
		{ size: 'half', label: 'Half and half', icon: Columns2 },
		{ size: 'full', label: 'Full screen', icon: Maximize2 }
	];

	function sized(size: OpenSize) {
		const next = d.size === size ? 'side' : size;
		ui.dock.resize(store.id, next);
		if (next === 'full') enterFullscreen();
	}

	// ── Full screen takes the browser's whole screen too (no tabs, no address bar; the desktop app's window, which
	// WebKitGTK makes full screen for the page). Refused, the dock is full size in the page as before. Any other size
	// (Half, the button again, closing, dragging) leaves it, and leaving it (Esc) puts the dock back beside the screen.
	let fullscreen = $state(false);
	function enterFullscreen() {
		if (document.fullscreenElement || !document.documentElement.requestFullscreen) return;
		document.documentElement.requestFullscreen().then(
			() => (fullscreen = true),
			() => {}
		);
	}
	$effect(() => {
		if (d.size !== 'full' && fullscreen && document.fullscreenElement) void document.exitFullscreen().catch(() => {});
	});
	$effect(() => {
		const id = store.id;
		const change = () => {
			if (document.fullscreenElement || !fullscreen) return;
			fullscreen = false;
			if (ui.dock.at(id).size === 'full') ui.dock.resize(id, 'side');
		};
		document.addEventListener('fullscreenchange', change);
		return () => document.removeEventListener('fullscreenchange', change);
	});
	// leaving the course (or the dock going away) leaves full screen
	$effect(() => () => {
		if (untrack(() => fullscreen) && document.fullscreenElement) void document.exitFullscreen().catch(() => {});
	});

	// ── drag the edge (resize.ts)
	let el = $state<HTMLElement>();
	/** what the screen and the dock share, while the edge is held */
	let held = $state<Room | null>(null);
	/** letting go here closes the dock */
	let closing = $state(false);
	/** how far the dock is slid from where it is laid out, in px */
	let slid = $state(0);
	const keep = keepUp(
		(to) => {
			const start = performance.now();
			if (to.size === 'side') ui.dock.setWidth(store.id, to.width);
			else if (to.size !== d.size) ui.dock.resize(store.id, to.size);
			flushSync();
			void el!.offsetWidth; // asking for it is what lays the page out
			return performance.now() - start;
		},
		(to) => (slid = to ? el!.offsetWidth - to.width : 0)
	);
	const follow = perFrame((x: number) => {
		const to = aim(x, held!);
		closing = to.closing;
		keep.to(to);
	});
	function grab(e: PointerEvent) {
		if (e.button !== 0 || !area) return;
		const r = area.getBoundingClientRect();
		const s = getComputedStyle(area);
		held = { left: r.left + parseFloat(s.paddingInlineStart), right: r.right, gap: parseFloat(s.columnGap) };
		const edge = e.currentTarget as HTMLElement;
		edge.setPointerCapture(e.pointerId);
		// for the arrow keys: a press here selects no text (below), and so would not take the focus either
		edge.focus({ preventScroll: true });
	}
	function drop(e: PointerEvent) {
		if (!held) return;
		if (e.type === 'pointerup') {
			follow.flush();
			keep.settle();
			if (closing) ui.dock.close(store.id);
			else ui.dock.save();
		} else {
			// called off, it stays where it was last laid out
			follow.stop();
			keep.stop();
		}
		held = null;
		closing = false;
	}
	$effect(() => () => {
		follow.stop();
		keep.stop();
	});
	function edgeKey(e: KeyboardEvent) {
		const step = e.key === 'ArrowLeft' ? 32 : e.key === 'ArrowRight' ? -32 : 0;
		if (!step) return;
		e.preventDefault();
		ui.dock.setWidth(store.id, (d.size === 'side' ? d.width : DOCK_MIN) + step);
		ui.dock.save();
	}
</script>

<aside
	class="dock dx-pane"
	class:focusing={!!focus}
	class:closing
	class:dragging={!!held}
	class:sliding={slid !== 0}
	style:transform={slid ? `translateX(${slid}px)` : undefined}
	data-size={d.size}
	aria-label="Agents"
	bind:this={el}
>
	<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
	<div
		class="edge"
		role="separator"
		aria-orientation="vertical"
		aria-label="Resize the dock: drag, or arrow keys"
		aria-valuenow={d.width}
		aria-valuemin={DOCK_MIN}
		tabindex="0"
		title="Drag to resize: to the middle for half and half, to the left for full screen"
		onpointerdown={grab}
		onpointermove={(e) => held && follow(e.clientX)}
		onpointerup={drop}
		onpointercancel={drop}
		onmousedown={(e) => e.preventDefault()}
		onkeydown={edgeKey}
	></div>

	{#if focus}
		<header class="bar focus-bar">
			<span class="focus-name">{shown?.chat?.title ?? ''}</span>
			<span class="grow"></span>
			<Button variant="quiet" onclick={focus}>Show everything <kbd class="k">esc</kbd></Button>
		</header>
	{:else}
		<header class="bar" class:narrow={barWidth > 0 && barWidth <= 418} bind:clientWidth={barWidth}>
			<div class="tabs" role="tablist" aria-label="Open chats">
				{#each tabs as t (t.id)}
					{@const on = t.id === shown?.id}
					{@const title = t.chat ? t.chat.title : t.draft ? 'New chat' : (t.view?.label ?? '')}
					<div class="tab dx-dith" class:on {@attach (el) => void (on && el.scrollIntoView({ block: 'nearest', inline: 'nearest' }))}>
						<button type="button" role="tab" aria-selected={on} title={t.chat ? `${ROLE_LABEL[t.chat.role]}: ${title}` : title} onclick={() => ui.dock.pick(store.id, t.id)}>
							{#if t.chat || t.draft}{@const r = t.chat?.role ?? t.draft!.role}<span class="tile" style:background={hueAccent(ROLE_HUE[r])} aria-hidden="true">{ROLE_LABEL[r][0]}</span>{/if}
							{#if t.chat?.parentId}<GitBranch size={12} aria-hidden="true" />{/if}
							<span class="name">{title}</span>
							{#if t.chat?.status === 'working'}<Orbit size={14} label="Working" />{:else if t.chat?.status === 'asking'}<span class="turn" title="Your turn" aria-label="Your turn"></span>{/if}
						</button>
						<button type="button" class="x" aria-label={`Close ${title}`} title="Close tab" onclick={() => closeTab(t)}><X /></button>
					</div>
				{/each}
			</div>
			<button type="button" class="dx-icon add" aria-label="New chat" title="New chat" onclick={() => newChat()}><Plus /></button>
			<span class="grow"></span>
			<button type="button" class="pick dx-dith" aria-haspopup="true" aria-expanded={listOpen} onclick={() => (listOpen = !listOpen)}>
				<span class="pick-word">All chats</span> <span class="num count">{chats.length}</span>
				<ChevronDown size={13} aria-hidden="true" />
			</button>
			<div class="sizes" role="group" aria-label="Dock size">
				{#each SIZES as s (s.size)}
					<button
						type="button"
						class="dx-icon size dx-dith"
						aria-pressed={d.size === s.size}
						aria-label={s.label}
						title={d.size === s.size ? `${s.label}: on (press to put it back beside the screen)` : s.label}
						onclick={() => sized(s.size)}><s.icon /></button
					>
				{/each}
			</div>
			<button type="button" class="dx-icon close" aria-label="Close the dock" title="Close (press / to open it again)" onclick={() => ui.dock.close(store.id)}><X /></button>
		</header>
	{/if}

	<div class="body">
		{#if listOpen}
			<!-- svelte-ignore a11y_no_static_element_interactions -->
			<div class="list" bind:this={listEl} transition:dissolve={{ duration: 120 }} onkeydown={(e) => e.key === 'Escape' && (listOpen = false)}>
				<div class="list-head">
					<span class="dx-label">Every chat in this course</span>
					<Button variant="quiet" onclick={() => ((listOpen = false), newChat())}>
						{#snippet icon()}<Plus />{/snippet}New chat
					</Button>
				</div>
				<ChatList
					{chats}
					active={shown?.chat?.id ?? null}
					open={d.tabs}
					onpick={(id) => {
						ui.dock.pick(store.id, id);
						listOpen = false;
					}}
					ondelete={(ids) => deleteChats(store, ids)}
				/>
			</div>
		{/if}
		{#if shown?.chat}
			{#key shown.chat.id}<ChatView {store} chat={shown.chat} />{/key}
		{:else if shown?.draft}
			<NewChatView {store} draft={shown.draft} />
		{:else if shown?.view}
			{@const View = shown.view.component}
			<View {store} size={d.size} />
		{:else}
			<div class="empty">
				<h2 class="dx-title">Learn with the tutor</h2>
				<p class="dx-soft">Agents teach, build the map and answer your questions here, next to whatever you are looking at. Select any part of an answer to open a new chat from it.</p>
				<ul class="roles">
					<li>
						<button type="button" class="role dx-dith" disabled={teaching} aria-busy={teaching || undefined} onclick={teachMe}>
							<span class="dx-label">Tutor</span><span>Teach me something: anything in the course. It asks what you want to learn.</span>
						</button>
					</li>
					<li>
						<button type="button" class="role dx-dith" onclick={() => newChat('guide')}><span class="dx-label">Guide</span><span>{ROLE_ABOUT.guide}</span></button>
					</li>
					<li>
						<button type="button" class="role dx-dith" onclick={() => newChat('builder')}><span class="dx-label">Builder</span><span>{ROLE_ABOUT.builder}</span></button>
					</li>
				</ul>
				<Button variant="primary" onclick={() => newChat()}>Start a chat</Button>
			</div>
		{/if}
	</div>
</aside>

<style>
	/* each tab's role tile: guide, tutor or builder in its own colour */
	.tile {
		flex: none;
		display: grid;
		place-items: center;
		inline-size: 15px;
		block-size: 15px;
		color: var(--dx-on-accent);
		font: 10px/1 var(--dx-pixel);
	}
	.dock {
		position: relative;
		display: grid;
		grid-template-rows: auto minmax(0, 1fr);
		min-block-size: 0;
		min-inline-size: 0;
		background: var(--dx-pane-full);
		transition: opacity 120ms var(--dx-ease);
	}
	.dock.closing {
		opacity: 0.35;
	}
	/* slid to the pointer: a layer of its own, which moves without being drawn again, over the screen. What it uncovers
	   at its right when it widens is more of the same pane, from under its rounded corners on */
	.dock.sliding {
		z-index: 4;
		will-change: transform;
	}
	.dock.sliding::after {
		content: '';
		position: absolute;
		z-index: -1;
		inset-block: -1px;
		inset-inline-start: calc(100% - 16px);
		inline-size: 100vw;
		background: inherit;
		border-block: 1px solid var(--dx-line);
	}
	.edge {
		position: absolute;
		z-index: 3;
		inset-block: 0;
		inset-inline-start: -6px;
		inline-size: 9px;
		cursor: col-resize;
		touch-action: none;
	}
	.edge::after {
		content: '';
		position: absolute;
		inset-block: 0;
		inset-inline-start: 4px;
		inline-size: 1px;
		background: transparent;
		transition: background 120ms var(--dx-ease);
	}
	.edge:hover::after,
	.edge:focus-visible::after,
	.dragging .edge::after {
		background: var(--dx-accent);
	}
	.edge:focus-visible {
		outline: none;
	}
	.bar {
		display: flex;
		align-items: center;
		gap: 4px;
		min-inline-size: 0;
		padding: 5px 6px;
		border-block-end: 1px solid var(--dx-line);
	}
	/* Focus mode: the lesson's name and the one way out; no edge to drag */
	.focus-bar {
		padding-inline: 14px 8px;
	}
	.focus-name {
		overflow: hidden;
		font: 12px var(--dx-mono);
		color: var(--dx-ink-2);
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.focusing .edge {
		display: none;
	}
	.k {
		margin-inline-start: 6px;
		font: 11px var(--dx-mono);
		opacity: 0.7;
	}
	.tabs {
		display: flex;
		gap: 2px;
		min-inline-size: 0;
		overflow-x: auto;
		scrollbar-width: none;
	}
	.tab {
		flex: none;
		display: inline-flex;
		align-items: center;
		max-inline-size: 220px;
		border: 1px solid transparent;
		border-radius: var(--dx-r);
		color: var(--dx-ink-3);
	}
	.tab:hover {
		color: var(--dx-ink);
	}
	.tab.on {
		color: var(--dx-ink);
		border-color: var(--dx-line-2);
	}
	.tab > button:first-child {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-inline-size: 0;
		min-block-size: 30px;
		padding: 0 4px 0 10px;
		background: none;
		border: 0;
		font-size: 13px;
		color: inherit;
		cursor: pointer;
	}
	.tab :global(svg) {
		flex: none;
	}
	.name {
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.turn {
		flex: none;
		inline-size: 6px;
		block-size: 6px;
		border-radius: 1px;
		background: var(--dx-accent);
	}
	.x {
		display: inline-grid;
		place-items: center;
		flex: none;
		inline-size: 20px;
		block-size: 20px;
		margin-inline-end: 4px;
		padding: 0;
		border: 0;
		border-radius: 2px;
		background: none;
		color: var(--dx-ink-3);
		cursor: pointer;
		opacity: 0;
	}
	.tab:hover .x,
	.tab.on .x,
	.x:focus-visible {
		opacity: 1;
	}
	.x:hover {
		color: var(--dx-ink);
		background: var(--dx-line-2);
	}
	.x :global(svg) {
		inline-size: 12px;
		block-size: 12px;
	}
	.add {
		inline-size: 28px;
		block-size: 28px;
	}
	.grow {
		flex: 1;
		min-inline-size: 4px;
	}
	.pick {
		flex: none;
		display: inline-flex;
		align-items: center;
		gap: 6px;
		min-block-size: 28px;
		padding: 0 8px;
		background: none;
		border: 1px solid transparent;
		border-radius: var(--dx-r);
		font-family: var(--dx-mono);
		font-size: 11.5px;
		color: var(--dx-ink-2);
		white-space: nowrap;
		cursor: pointer;
	}
	.pick:hover,
	.pick[aria-expanded='true'] {
		color: var(--dx-ink);
		border-color: var(--dx-line-2);
	}
	.count {
		color: var(--dx-ink-3);
	}
	.sizes {
		display: inline-flex;
		flex: none;
		gap: 1px;
		padding-inline-start: 4px;
		margin-inline-start: 2px;
		border-inline-start: 1px solid var(--dx-line);
	}
	.size,
	.close {
		inline-size: 28px;
		block-size: 28px;
	}
	.size[aria-pressed='true'] {
		color: var(--dx-ink);
		border-color: color-mix(in oklch, var(--dx-accent) 55%, transparent);
	}
	.size :global(svg) {
		inline-size: 15px;
		block-size: 15px;
	}
	.body {
		position: relative;
		min-block-size: 0;
		display: grid;
	}
	/* over the chat: solid, so nothing of it shows through */
	.list {
		position: absolute;
		z-index: 20;
		inset-block-start: 0;
		inset-inline: 0;
		max-block-size: min(70%, 520px);
		overflow: auto;
		background: var(--dx-pane-solid);
		border: 1px solid var(--dx-line-2);
		border-block-start: 0;
		box-shadow: 0 24px 40px -16px oklch(0 0 0 / 0.7);
	}
	.list-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		padding: 6px 8px 2px 12px;
	}
	.empty {
		align-self: center;
		justify-self: center;
		max-inline-size: 460px;
		display: grid;
		gap: 16px;
		justify-items: start;
		padding: 28px;
	}
	.empty h2 {
		font-size: 22px;
	}
	.roles {
		list-style: none;
		margin: 0 -10px;
		padding: 0;
		display: grid;
		gap: 2px;
		font-size: 13px;
		color: var(--dx-ink-2);
	}
	.role {
		display: grid;
		grid-template-columns: 64px minmax(0, 1fr);
		gap: 10px;
		inline-size: 100%;
		min-block-size: var(--dx-tap);
		padding: 6px 10px 8px;
		border: 0;
		border-radius: var(--dx-r);
		background: none;
		text-align: start;
		cursor: pointer;
	}
	.role:hover {
		color: var(--dx-ink);
	}
	.role:disabled {
		cursor: progress;
	}
	.role .dx-label {
		padding-block-start: 2px;
	}
	/* narrow side column: the words of All chats go, the count stays */
	.narrow .pick-word {
		display: none;
	}
	@media (pointer: coarse) {
		.tab > button:first-child,
		.pick {
			min-block-size: 40px;
		}
		.x {
			opacity: 1;
		}
	}
	@media (max-width: 760px) {
		.dock {
			border: 0;
			padding-block-end: env(safe-area-inset-bottom);
		}
		.edge,
		.sizes {
			display: none;
		}
		.pick-word {
			display: none;
		}
	}
</style>
