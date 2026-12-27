<script lang="ts">
	import type { Snippet } from 'svelte';
	import { page } from '$app/state';
	import { replaceState } from '$app/navigation';
	import MapIcon from '@lucide/svelte/icons/map';
	import GraduationCap from '@lucide/svelte/icons/graduation-cap';
	import MessagesSquare from '@lucide/svelte/icons/messages-square';
	import Layers from '@lucide/svelte/icons/layers';
	import ListChecks from '@lucide/svelte/icons/list-checks';
	import FileStack from '@lucide/svelte/icons/file-stack';
	import Settings from '@lucide/svelte/icons/settings';
	import Search from '@lucide/svelte/icons/search';
	import Share2 from '@lucide/svelte/icons/share-2';
	import BellIcon from '@lucide/svelte/icons/bell';
	import Ellipsis from '@lucide/svelte/icons/ellipsis';
	import Play from '@lucide/svelte/icons/play';
	import ChevronDown from '@lucide/svelte/icons/chevron-down';
	import UserRound from '@lucide/svelte/icons/user-round';
	import Settings2 from '@lucide/svelte/icons/settings-2';
	import PanelLeftClose from '@lucide/svelte/icons/panel-left-close';
	import PanelLeftOpen from '@lucide/svelte/icons/panel-left-open';
	import BookOpen from '@lucide/svelte/icons/book-open';
	import Library from '@lucide/svelte/icons/library';
	import ChevronRight from '@lucide/svelte/icons/chevron-right';
	import { onMount, untrack } from 'svelte';
	import DitherFill from '#lib/dx/DitherFill.svelte';
	import Logo from '#lib/dx/Logo.svelte';
	import { dissolve } from '#lib/dx/dither.ts';
	import { ink } from '#lib/dx/theme.svelte.ts';
	import AgentBanner from '#lib/components/AgentBanner.svelte';
	import CourseSwitcher from '#lib/components/CourseSwitcher.svelte';
	import Bell from '#lib/components/bell/Bell.svelte';
	import QuizSheet from '#lib/components/QuizSheet.svelte';
	import Dock from '#lib/components/dock/Dock.svelte';
	import { EDGE_BASE, edgeGlow } from '#lib/components/dock/edge.ts';
	import WhatsNext from '#lib/components/WhatsNext.svelte';
	import { live } from '#lib/api/events.svelte.ts';
	import { playStep, startPriming, withResumeSources } from '#lib/actions.ts';
	import { PRIME_KEY, primable } from '#lib/priming.ts';
	import { places } from '#lib/options.ts';
	import { countdown, minutes } from '#lib/format.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { account, initials } from '#lib/account.svelte.ts';
	import { comfort } from '#lib/comfort/comfort.svelte.ts';
	import { bursts } from '#lib/comfort/bursts.svelte.ts';
	import { examLine } from '#lib/comfort/calm.ts';

	/**
	 * The course shell. Down the left, one sidebar: the logo with search, share and your profile; Continue, today's
	 * one next step; the sections; and Collapse (`[`). Folded (by hand, or on its own under 1140px) it floats over the
	 * screen as a slim rail: the logo and tools, the play button, one button each for Study and Course (their sections
	 * in a panel beside them on hover), and Expand at the foot, the only way to the whole sidebar. On the right, the
	 * agent dock: the course's chats in tabs, beside the screen, half and half, or full screen over everything, the
	 * sidebar too, which comes back over it while the pointer is at the left edge (`/`
	 * opens it and puts the cursor in its box). On phones a top row holds the course and the play button, the
	 * sections move to a tab bar at the bottom, and the dock is a full-screen layer. The play button continues what
	 * the learner was last on while it is unfinished, else begins today's next step. Focus mode (a comfort setting):
	 * while a tutor chat is on screen, the sidebar and the other panes go and the lesson fills the screen; Show
	 * everything (Esc) brings them back for that one. Calm mode says the exam's date, not a countdown.
	 */
	let { children }: { children: Snippet } = $props();

	const id = $derived(page.params.id ?? '');
	// with what Begin's Continue reads (actions.ts, withResumeSources)
	const store = $derived(withResumeSources(live.course(id)));
	const g = $derived(store.graph.value!);
	const when = $derived(countdown(g.course.examAt));
	const today = $derived(store.plan.value?.days[0]);
	const todayMin = $derived(today?.items.reduce((s, i) => s + (i.done ? 0 : i.minutes), 0));
	const sub = $derived(
		[
			g.course.quick && g.course.examAt === null
				? 'Quick cram'
				: g.course.examAt === null
					? 'Open-ended'
					: when.days !== null && when.days >= 0
						? examLine({ label: g.course.examLabel || 'Exam', examAt: g.course.examAt, calm: comfort.calm })
						: when.words,
			todayMin === undefined ? '' : todayMin === 0 ? 'today done' : `${minutes(todayMin)} today`
		]
			.filter(Boolean)
			.join(' · ')
	);

	type Place = { href: string; label: string; icon: typeof MapIcon; phone: boolean; group: 'Study' | 'Course' };
	const NAV: Place[] = [
		{ href: '', label: 'Map', icon: MapIcon, phone: true, group: 'Study' },
		{ href: '/tutor', label: 'Tutor', icon: MessagesSquare, phone: true, group: 'Study' },
		{ href: '/review', label: 'Review', icon: Layers, phone: true, group: 'Study' },
		{ href: '/quizzes', label: 'Quizzes', icon: ListChecks, phone: false, group: 'Study' },
		{ href: '/progress', label: 'Exam prep', icon: GraduationCap, phone: true, group: 'Course' },
		{ href: '/sources', label: 'Sources', icon: FileStack, phone: false, group: 'Course' },
		{ href: '/settings', label: 'Settings', icon: Settings, phone: false, group: 'Course' }
	];
	const GROUPS = ['Study', 'Course'] as const;
	const here = $derived(page.url.pathname.replace(`/c/${id}`, ''));
	// a unit's page is part of the map
	const isOn = (href: string) => (href === '' ? here === '' || here === '/' || here.startsWith('/unit/') : here.startsWith(href));
	// without Review while the course's flashcards are off
	const shown = $derived(places(NAV, g.course));
	const rest = $derived(shown.filter((n) => !n.phone));
	const restOn = $derived(rest.some((n) => isOn(n.href)));

	const dock = $derived(ui.dock.at(id));
	const dockOpen = $derived(ui.dock.isOpen(id));
	// what is on screen now, so Continue never points at it: the chat showing in the open dock
	const onScreen = $derived(dockOpen ? (ui.dock.activeChat(id) ?? null) : null);
	const play = $derived(playStep(store, onScreen));

	// ── comfort: focus mode, and short bursts in a tutor chat ──
	const activeChat = $derived(dockOpen ? store.chats.find((c) => c.id === ui.dock.activeChat(id)) : undefined);
	const lesson = $derived(activeChat?.role === 'tutor' ? activeChat : undefined);
	const focusKey = $derived(lesson ? `chat:${lesson.id}` : null);
	/** a tutor lesson in focus: the dock fills the screen */
	const focused = $derived(focusKey !== null && !ui.dock.phone && comfort.focusing(focusKey));
	$effect(() => {
		if (comfort.shortBursts && activeChat?.role === 'tutor') return bursts.study();
	});
	// the tutor's turn over is the chat's natural stop
	let tutorWorking = false;
	$effect(() => {
		const working = activeChat?.status === 'working';
		if (tutorWorking && !working && comfort.shortBursts) untrack(() => bursts.stop());
		tutorWorking = working;
	});

	// a chat link (`?chat=`, or `?dock=1` for the dock alone) opens the dock; the address is tidied after
	$effect(() => {
		const q = page.url.searchParams;
		const chat = q.get('chat');
		if (!chat && !q.has('dock')) return;
		untrack(() => {
			ui.dock.open({ courseId: id, chatId: chat ?? undefined });
			const url = new URL(page.url.href);
			url.searchParams.delete('chat');
			url.searchParams.delete('dock');
			replaceState(url, page.state);
		});
	});

	// phone: the sections that don't fit the tab bar, plus Share and the palette
	let more = $state(false);
	let moreEl = $state<HTMLElement>();
	$effect(() => {
		if (!more) return;
		const away = (e: PointerEvent) => {
			const t = e.target as HTMLElement;
			if (!moreEl?.contains(t) && !t.closest('.more-btn')) more = false;
		};
		addEventListener('pointerdown', away);
		return () => removeEventListener('pointerdown', away);
	});
	$effect(() => {
		void page.url.pathname;
		more = false;
	});

	/**
	 * The profile behind the square button at the top of the sidebar: your face (`account.who`: the photo uploaded
	 * here, else Google's, else initials), opening You; with no profile, a neutral Settings (look and account) that
	 * leads to the same page. Never a sign-in prompt: signing in lives in the header of You.
	 */
	void account.load();
	const profile = $derived.by((): { href: string; name: string; initials: string; picture: string } => {
		const who = account.who;
		if (!who) return { href: '/profile', name: 'Settings', initials: '', picture: '' };
		return { href: '/profile', name: who.name, initials: initials(who.name), picture: who.picture };
	});

	// the sidebar: full, or folded to the floating rail. `auto` folds it under 1140px; Collapse (or `[`) picks for good.
	const RAIL_KEY = 'cram.rail';
	let railPick = $state<'auto' | 'open' | 'shut'>('auto');
	let narrow = $state(false);
	const strip = $derived(railPick === 'shut' || (railPick === 'auto' && narrow));
	onMount(() => {
		const saved = localStorage.getItem(RAIL_KEY);
		if (saved === 'open' || saved === 'shut') railPick = saved;
		const mq = matchMedia('(max-width: 1140px)');
		narrow = mq.matches;
		const on = () => (narrow = mq.matches);
		mq.addEventListener('change', on);
		return () => mq.removeEventListener('change', on);
	});
	function toggleRail() {
		railPick = strip ? 'open' : 'shut';
		localStorage.setItem(RAIL_KEY, railPick);
	}
	// Begin: the accent outline thickens and the dither rises while pointed at; pressed, it fills. The arrow beside it
	// opens What's next (its chooser), hung off whichever Begin shows: the sidebar's, or the phone's top row.
	let beginHot = $state(false);
	let beginDown = $state(false);
	const beginLift = $derived(beginDown ? 1 : beginHot ? 0.5 : 0);
	let anchors = $state<{ top?: HTMLElement; rail?: HTMLElement }>({});
	const choosing = $derived(ui.whatsNext === id);
	// folded unless expanded with the button at its foot (or `[`); Study and Course show their sections on hover
	const folded = $derived(strip);
	// full-screen chat: the pointer at the left edge brings the sidebar back over it; it goes again once the pointer is
	// past the sidebar (and its Study / Course panels), whichever way it got there, or the dock leaves full screen
	const edgeOn = $derived(dockOpen && dock.size === 'full' && !ui.dock.phone && !focused);
	let edgeHover = $state(false);
	const edgePeek = $derived(edgeHover && edgeOn);
	let railEl = $state<HTMLElement>();
	$effect(() => {
		if (!edgeOn) edgeHover = false;
	});
	$effect(() => {
		if (!edgePeek) return;
		const away = (e: PointerEvent) => {
			const r = railEl?.getBoundingClientRect();
			if (r && e.clientX > r.right + 16 && !railEl?.contains(e.target as Node)) edgeHover = false;
		};
		addEventListener('pointermove', away);
		return () => removeEventListener('pointermove', away);
	});
	// and a sign that it is there: a faint accent strip down the left edge the whole time the dock is full screen,
	// brightening and swelling smoothly as the pointer nears it from EDGE_REACH px (`edgeGlow`), its bulge and handle
	// level with the pointer; read once per frame
	let glow = $state({ g: EDGE_BASE, y: 0 });
	$effect(() => {
		if (!edgeOn) return;
		let x = Number.NaN;
		let y = innerHeight / 2;
		let frame = 0;
		const show = () => {
			frame = 0;
			glow = { g: edgeGlow(x), y };
		};
		const ask = () => (frame ||= requestAnimationFrame(show));
		const near = (e: PointerEvent) => {
			if (e.pointerType === 'touch') return;
			x = e.clientX;
			y = e.clientY;
			ask();
		};
		// the pointer left the window: back to the baseline, wherever it left
		const gone = (e: PointerEvent) => {
			if (e.relatedTarget) return;
			x = Number.NaN;
			ask();
		};
		show();
		addEventListener('pointermove', near);
		addEventListener('pointerout', gone);
		return () => {
			cancelAnimationFrame(frame);
			removeEventListener('pointermove', near);
			removeEventListener('pointerout', gone);
		};
	});

	let area = $state<HTMLElement>();

	function key(e: KeyboardEvent) {
		const t = e.target as HTMLElement | null;
		const typing = t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName));
		if (typing || e.ctrlKey || e.metaKey) return;
		if (e.key === '/') {
			e.preventDefault();
			ui.dock.open({ courseId: id, focus: true });
		} else if (e.key === '[' && !e.altKey && !ui.dock.phone) {
			e.preventDefault();
			toggleRail();
		} else if (e.key === 'Escape' && more) {
			more = false;
		} else if (e.key === 'Escape' && focused && focusKey && !e.defaultPrevented && !document.querySelector('[aria-modal="true"]')) {
			e.preventDefault();
			comfort.leave(focusKey);
		} else if (e.key.toUpperCase() === PRIME_KEY && !e.shiftKey && !e.altKey && !e.defaultPrevented && g.units.length && primable(g.course) && !document.querySelector('[aria-modal="true"]')) {
			// find what you know (or resume it, or check again) from any screen of the course, unless a sheet is open
			e.preventDefault();
			void startPriming(store);
		}
	}
</script>

<svelte:window onkeydown={key} />

{#snippet begin(compact: boolean, where: 'top' | 'rail')}
	{#if play}
		<div class="begin-wrap" class:compact bind:this={anchors[where]}>
			<button
				type="button"
				class="begin"
				class:compact
				title={play.title}
				aria-label={`${play.verb}: ${play.step.label}`}
				onclick={play.step.run}
				onpointerenter={() => (beginHot = true)}
				onpointerleave={() => ((beginHot = false), (beginDown = false))}
				onpointerdown={() => (beginDown = true)}
				onpointerup={() => (beginDown = false)}
				onfocus={() => (beginHot = true)}
				onblur={() => (beginHot = false)}
				data-tip={`${play.verb} · ${play.step.label}`}
			>
				<DitherFill ramp="up" from={-0.85} to={0.34} lift={beginLift} cell={3} colors={[ink.accent]} />
				<span class="play" aria-hidden="true"><Play /></span>
				{#if !compact}
					<span class="go-text">
						<span class="go-line"><b>Continue</b> {play.step.label.replace(/^Learn: /, '')}</span>
					</span>
				{/if}
			</button>
			{#if !(compact && where === 'rail')}
				<button
					type="button"
					class="choose dx-dith"
					class:on={choosing}
					data-choose
					aria-haspopup="dialog"
					aria-expanded={choosing}
					aria-label="What’s next: choose something else"
					title="What’s next: choose something else"
					data-tip="What’s next"
					onclick={() => (ui.whatsNext = choosing ? null : id)}><ChevronDown aria-hidden="true" /></button
				>
			{/if}
		</div>
	{/if}
{/snippet}

{#snippet links(group: (typeof GROUPS)[number])}
	{#each shown.filter((n) => n.group === group) as n (n.label)}
		{@const on = isOn(n.href)}
		<a href={`/c/${id}${n.href}`} class="place dx-dith" class:on aria-current={on ? 'page' : undefined}>
			<n.icon aria-hidden="true" />
			<span class="label">{n.label}</span>
		</a>
	{/each}
{/snippet}

{#if edgeOn}
	<div class="edge-glow" class:out={edgePeek} aria-hidden="true" style:--g={glow.g} style:--n={(glow.g - EDGE_BASE) / (1 - EDGE_BASE)} style:--y={`${glow.y}px`}>
		<i class="edge-line"></i>
		<i class="edge-bulge"></i>
		<span class="edge-handle"><ChevronRight /></span>
	</div>
	<div class="edge-hot" aria-hidden="true" onpointerenter={() => (edgeHover = true)}></div>
{/if}
<div
	class="shell"
	class:strip
	class:folded
	class:focus={focused}
	class:edge-peek={edgePeek}
	class:dock-open={dockOpen}
	data-dock={focused ? 'full' : !dockOpen ? 'closed' : dock.size}
>
	<header class="top dx-pane">
		<a href="/" class="home" aria-label="CRAM, all courses" title="All courses"><Logo size={22} word={false} /></a>
		<CourseSwitcher current={g.course} {sub} />
		<span class="grow"></span>
		{@render begin(true, 'top')}
	</header>

	<aside class="rail dx-pane" aria-label="Course sidebar" bind:this={railEl}>
		<div class="head">
			<a href="/" class="home" aria-label="CRAM, all courses" title="All courses" data-tip="All courses"><Logo size={22} word={!folded} /></a>
			<div class="tools">
				<button type="button" class="tool dx-dith" title="Go to or do (Ctrl K)" aria-label="Go to or do" data-tip="Go to or do · ctrl k" onclick={() => (ui.palette = true)}><Search aria-hidden="true" /></button>
				<Bell side>
					{#snippet trigger({ unread, open, toggle })}
						<button type="button" class="tool dx-dith" aria-haspopup="dialog" aria-expanded={open} title={unread ? `Inbox · ${unread} new` : 'Inbox'} aria-label={unread ? `Inbox, ${unread} new` : 'Inbox'} data-tip={unread ? `Inbox · ${unread} new` : 'Inbox'} onclick={toggle}
							><BellIcon aria-hidden="true" />{#if unread}<span class="pending" aria-hidden="true"></span>{/if}</button
						>
					{/snippet}
				</Bell>
				<button
					type="button"
					class="tool dx-dith"
					title={g.course.share ? (g.course.share.stale ? 'Share: changed since the last publish' : 'Share: published') : 'Share this course'}
					aria-label={g.course.share?.stale ? 'Share this course (changed since the last publish)' : 'Share this course'}
					data-tip="Share"
					onclick={() => (ui.share = id)}
					><Share2 aria-hidden="true" />{#if g.course.share?.stale}<span class="pending" aria-hidden="true"></span>{/if}</button
				>
				<a href={profile.href} class="tool me dx-dith" title={profile.name} aria-label={profile.name} data-tip={profile.name}
					>{#if profile.picture}<img src={profile.picture} alt="" referrerpolicy="no-referrer" />{:else if profile.initials}<span class="ini">{profile.initials}</span>{:else}<Settings2 aria-hidden="true" />{/if}</a
				>
			</div>
		</div>
		<div class="go">
			{@render begin(folded, 'rail')}
			<span class="rail-label" aria-hidden="true">Continue</span>
		</div>
		<!-- folded: one button per group, its sections in a panel beside it while pointed at (or focused) -->
		<div class="mini" aria-hidden={!folded}>
			{#each [{ group: 'Study', href: '', icon: BookOpen }, { group: 'Course', href: '/progress', icon: Library }] as const as m (m.group)}
				<div class="fly">
					<a href={`/c/${id}${m.href}`} class="place dx-dith" class:on={NAV.some((n) => n.group === m.group && isOn(n.href))} aria-haspopup="true"
						><m.icon aria-hidden="true" /><span class="rail-label">{m.group}</span></a
					>
					<div class="flyout">
						<nav class="fly-panel dx-pane dx-raised" aria-label={m.group}>
							<span class="group-label dx-label">{m.group}</span>
							{@render links(m.group)}
						</nav>
					</div>
				</div>
			{/each}
		</div>
		<nav class="places" aria-label="Course">
			{#each GROUPS as group (group)}
				<div class="group">
					<span class="group-label dx-label">{group}</span>
					{@render links(group)}
				</div>
			{/each}
		</nav>
		<div class="foot">
			<button type="button" class="place dx-dith" title={strip ? 'Expand the sidebar ([)' : 'Collapse the sidebar ([)'} aria-label={strip ? 'Expand the sidebar' : 'Collapse the sidebar'} aria-expanded={!strip} data-tip="Expand · [" onclick={toggleRail}>
				{#if strip}<PanelLeftOpen aria-hidden="true" />{:else}<PanelLeftClose aria-hidden="true" />{/if}<span class="label">{strip ? 'Expand' : 'Collapse'}</span><kbd class="hint-key">[</kbd>
			</button>
		</div>
	</aside>

	<div class="area" bind:this={area} style:--dock-w={`${dock.width}px`}>
		<main class="main">
			<div class="banner"><AgentBanner /></div>
			<div class="screen">{@render children()}</div>
		</main>
		{#if dockOpen}
			<div class="dock-slot" transition:dissolve={{ duration: 160 }}><Dock {store} {area} focus={focused ? () => focusKey && comfort.leave(focusKey) : undefined} /></div>
		{/if}
	</div>

	<nav class="tabbar dx-pane" aria-label="Course">
		{#each shown.filter((n) => n.phone) as n (n.label)}
			{@const on = isOn(n.href) && !dockOpen}
			<a href={`/c/${id}${n.href}`} class="dx-dith" class:on aria-current={on ? 'page' : undefined} onclick={() => ui.dock.close(id)}>
				<n.icon aria-hidden="true" />
				<span>{n.label}</span>
			</a>
		{/each}
		<button type="button" class="more-btn dx-dith" class:on={restOn && !dockOpen} aria-haspopup="menu" aria-expanded={more} onclick={() => (more = !more)}>
			<Ellipsis aria-hidden="true" />
			<span>More</span>
		</button>
		{#if more}
			<div class="more dx-pane dx-raised" role="menu" aria-label="More" bind:this={moreEl} transition:dissolve={{ duration: 120 }}>
				{#each rest as n (n.label)}
					<a role="menuitem" class="dx-dith" href={`/c/${id}${n.href}`} class:on={isOn(n.href)} aria-current={isOn(n.href) ? 'page' : undefined} onclick={() => ui.dock.close(id)}><n.icon aria-hidden="true" />{n.label}</a>
				{/each}
				<hr />
				<button
					type="button"
					role="menuitem"
					class="dx-dith"
					onclick={() => {
						more = false;
						ui.share = id;
					}}><Share2 aria-hidden="true" />Share{#if g.course.share?.stale}<span class="dx-hint">changed since the last publish</span>{/if}</button
				>
				<button
					type="button"
					role="menuitem"
					class="dx-dith"
					onclick={() => {
						more = false;
						ui.palette = true;
					}}><Search aria-hidden="true" />Go to or do</button
				>
				<a role="menuitem" class="dx-dith" href={profile.href}>{#if profile.initials}<UserRound aria-hidden="true" />You{:else}<Settings2 aria-hidden="true" />Settings{/if}</a>
			</div>
		{/if}
	</nav>
</div>

{#if ui.quizSheet && ui.quizSheet.courseId === id}<QuizSheet {store} />{/if}
{#if choosing}<WhatsNext {store} here={onScreen} anchor={ui.dock.phone ? anchors.top : anchors.rail} onclose={() => (ui.whatsNext = null)} />{/if}

<style>
	.shell {
		--rail: 232px;
		block-size: 100dvh;
		/* the dock slides past the window's edge while its own is dragged */
		overflow: clip;
		display: grid;
		grid-template-columns: var(--rail) minmax(0, 1fr);
		grid-template-rows: minmax(0, 1fr);
		grid-template-areas: 'rail area';
		gap: var(--dx-gap);
		padding: var(--dx-gap);
	}
	.top,
	.tabbar {
		display: none;
	}
	.home {
		display: inline-flex;
		align-items: center;
		flex: none;
		color: var(--dx-ink);
		text-decoration: none;
	}
	.home:hover {
		text-decoration: none;
	}
	.grow {
		flex: 1;
	}

	/* ── the sidebar ── */
	.rail {
		grid-area: rail;
		display: flex;
		flex-direction: column;
		gap: 10px;
		padding: 12px 8px 8px;
		min-block-size: 0;
	}
	.head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 4px;
		padding-inline-start: 6px;
		min-block-size: 32px;
	}
	.tools {
		display: flex;
		align-items: center;
		gap: 2px;
	}
	.tool {
		position: relative;
		display: grid;
		place-items: center;
		inline-size: 30px;
		block-size: 30px;
		padding: 0;
		background: none;
		border: 1px solid transparent;
		border-radius: var(--dx-r);
		color: var(--dx-ink-2);
		cursor: pointer;
		text-decoration: none;
	}
	.tool:hover {
		color: var(--dx-ink);
		border-color: var(--dx-line-2);
		text-decoration: none;
	}
	.tool :global(svg) {
		inline-size: 15px;
		block-size: 15px;
	}
	.me {
		border-color: var(--dx-line-2);
		background: var(--dx-sunk);
		overflow: hidden;
	}
	.ini {
		font-family: var(--dx-mono);
		font-size: 10.5px;
		color: var(--dx-ink);
	}
	.me img {
		inline-size: 100%;
		block-size: 100%;
		object-fit: cover;
	}
	.pending {
		position: absolute;
		inset-block-start: 4px;
		inset-inline-end: 4px;
		inline-size: 6px;
		block-size: 6px;
		border-radius: 1px;
		background: var(--dx-accent-ink);
	}

	/*
	 * Begin: square, a thin accent outline that thickens on hover while the accent dither rises from its foot. The
	 * arrow for What's next sits inside the same outline, past a hairline; folded, it hangs under the play square.
	 */
	.go {
		display: grid;
	}
	.begin-wrap {
		position: relative;
		display: flex;
		min-inline-size: 0;
		border-radius: var(--dx-r);
		background: var(--dx-sunk);
		outline: 1px solid color-mix(in oklch, var(--dx-accent) 70%, transparent);
		outline-offset: -1px;
		transition:
			outline-width 160ms var(--dx-ease),
			outline-color 160ms var(--dx-ease);
	}
	.begin-wrap:hover,
	.begin-wrap:focus-within {
		outline: 2px solid var(--dx-accent);
		outline-offset: -2px;
	}
	.begin {
		position: relative;
		isolation: isolate;
		overflow: hidden;
		flex: 1;
		display: flex;
		align-items: center;
		gap: 10px;
		min-inline-size: 0;
		min-block-size: 50px;
		padding: 7px 10px;
		background: none;
		border: 0;
		border-radius: var(--dx-r) 0 0 var(--dx-r);
		color: var(--dx-ink);
		font: inherit;
		text-align: start;
		cursor: pointer;
	}
	.begin:focus-visible,
	.choose:focus-visible {
		outline: 1px solid var(--dx-ink);
		outline-offset: -4px;
	}
	.begin > :not(:global(canvas)) {
		position: relative;
	}
	.choose {
		flex: none;
		display: grid;
		place-items: center;
		inline-size: 30px;
		padding: 0;
		background: none;
		border: 0;
		border-inline-start: 1px solid color-mix(in oklch, var(--dx-accent) 35%, transparent);
		border-radius: 0 var(--dx-r) var(--dx-r) 0;
		color: var(--dx-ink-2);
		cursor: pointer;
	}
	.choose:hover,
	.choose.on {
		color: var(--dx-ink);
	}
	.choose :global(svg) {
		inline-size: 15px;
		block-size: 15px;
		transition: rotate 160ms var(--dx-ease);
	}
	.choose.on :global(svg) {
		rotate: 180deg;
	}
	.play {
		display: grid;
		place-items: center;
		flex: none;
		inline-size: 28px;
		block-size: 28px;
		border: 1px solid color-mix(in oklch, var(--dx-accent) 60%, transparent);
		border-radius: var(--dx-r-sm);
		background: var(--dx-ground);
		color: var(--dx-accent-ink);
	}
	.play :global(svg) {
		inline-size: 13px;
		block-size: 13px;
		fill: currentColor;
	}
	.go-text {
		display: grid;
		min-inline-size: 0;
		line-height: 1.25;
	}
	/* "Continue · Tutor: Partial derivatives" may take two lines */
	.go-line {
		display: -webkit-box;
		-webkit-box-orient: vertical;
		-webkit-line-clamp: 2;
		line-clamp: 2;
		overflow: hidden;
		overflow-wrap: break-word;
		font-size: 13.5px;
		color: var(--dx-ink);
	}
	.go-line b {
		font-weight: 700;
	}
	.begin.compact {
		flex: none;
		min-block-size: 40px;
		padding: 5px;
		justify-content: center;
	}

	.places {
		flex: 1 1 auto;
		min-block-size: 0;
		overflow-y: auto;
		display: flex;
		flex-direction: column;
		gap: 14px;
		padding-block-start: 2px;
	}
	.group {
		display: grid;
		gap: 1px;
	}
	.group-label {
		padding: 0 10px 4px;
	}
	.place {
		display: flex;
		align-items: center;
		gap: 10px;
		min-block-size: 34px;
		padding: 0 10px;
		background: none;
		border: 0;
		border-radius: var(--dx-r);
		color: var(--dx-ink-2);
		font: inherit;
		font-size: 14px;
		text-align: start;
		text-decoration: none;
		white-space: nowrap;
		cursor: pointer;
	}
	.place :global(svg) {
		inline-size: 16px;
		block-size: 16px;
		flex: none;
	}
	.place:hover {
		color: var(--dx-ink);
		text-decoration: none;
	}
	.place.on {
		color: var(--dx-ink);
	}
	.hint-key {
		margin-inline-start: auto;
		opacity: 0;
		transition: opacity 120ms var(--dx-ease);
	}
	.place:hover .hint-key,
	.place:focus-visible .hint-key {
		opacity: 1;
	}
	.foot {
		margin-block-start: auto;
		display: grid;
		padding-block-start: 8px;
		border-block-start: 1px solid var(--dx-line);
	}
	/* the folded rail's one button per group: only while folded */
	.mini {
		display: none;
	}
	/* its sections, in a panel beside the rail while the group's button is pointed at or focused */
	.fly {
		position: relative;
	}
	.flyout {
		display: none;
		position: absolute;
		z-index: 45;
		inset-block-start: -10px;
		inset-inline-start: 100%;
		/* a bridge, so the pointer can cross from the button into the panel */
		padding-inline-start: 12px;
	}
	.fly:hover .flyout,
	.fly:focus-within .flyout {
		display: block;
	}
	.fly-panel {
		display: grid;
		gap: 1px;
		min-inline-size: 196px;
		padding: 10px 6px 6px;
	}

	/* Focus mode: the study alone, no sidebar (a lesson's dock is full size, `data-dock`) */
	.shell.focus {
		grid-template-columns: minmax(0, 1fr);
		grid-template-areas: 'area';
	}
	.shell.focus .rail {
		display: none;
	}
	.shell.focus .area {
		padding-inline-start: 0;
	}

	/* ── the screen and the dock ── */
	/* how wide the dock is: for `.area` alone. Inherited, as variables are, a drag of the dock's edge would have the
	   browser work out the style of every element in it again at each step (scripts/check-shell-vars.mjs) */
	@property --dock-w {
		syntax: '<length>';
		inherits: false;
		initial-value: 440px;
	}
	.area {
		grid-area: area;
		min-inline-size: 0;
		min-block-size: 0;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		grid-template-rows: minmax(0, 1fr);
		gap: var(--dx-gap);
	}
	.shell[data-dock='side'] .area {
		grid-template-columns: minmax(0, 1fr) min(var(--dock-w), calc(100% - 320px));
	}
	.shell[data-dock='half'] .area {
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
	}
	.shell[data-dock='full'] .main {
		display: none;
	}
	/* full screen: nothing is behind the chat but the sky, so the dock lets it show */
	.shell[data-dock='full'] :global(.dock) {
		background: none;
	}
	/* full screen: the dock covers the sidebar too (the phone layout has its own) */
	@media (min-width: 761px) {
		.shell[data-dock='full'] {
			grid-template-columns: minmax(0, 1fr);
			grid-template-areas: 'area';
		}
		.shell[data-dock='full'] .rail {
			display: none;
		}
		.shell.strip[data-dock='full'] .area {
			padding-inline-start: 0;
		}
		/* the strip at the left edge that brings the sidebar back over a full-screen chat */
		.edge-hot {
			position: fixed;
			z-index: 39;
			inset-block: 0;
			inset-inline-start: 0;
			inline-size: 12px;
		}
		/*
		 * The sign that the sidebar is there: an accent strip down the left edge, faint at any distance (`--g`, from
		 * edge.ts), and as the pointer comes near (`--n`, 0 far to 1 at the edge) a soft bulge and a handle swell out
		 * of it level with the pointer (`--y`). Fades in with full screen; never takes a click.
		 */
		.edge-glow {
			position: fixed;
			z-index: 38;
			inset-block: 0;
			inset-inline-start: 0;
			inline-size: 0;
			pointer-events: none;
			animation: edge-in 600ms var(--dx-ease) both;
		}
		.edge-glow > * {
			position: absolute;
			inset-inline-start: 0;
			transition:
				opacity 160ms linear,
				transform 160ms linear;
		}
		.edge-line {
			inset-block: 0;
			inline-size: 20px;
			opacity: calc(0.4 + 0.6 * var(--g));
			background:
				linear-gradient(to right, var(--dx-accent) 0 3px, transparent 3px),
				linear-gradient(to right, color-mix(in oklch, var(--dx-accent) 35%, transparent), transparent);
			transform-origin: left;
			transform: scaleX(calc(0.6 + 0.4 * var(--g)));
		}
		.edge-bulge {
			inset-block-start: 0;
			inline-size: 160px;
			block-size: 420px;
			background: radial-gradient(closest-side, color-mix(in oklch, var(--dx-accent) 50%, transparent), color-mix(in oklch, var(--dx-accent) 14%, transparent) 55%, transparent);
			opacity: calc(var(--n) * 1.2);
			transform: translate(-50%, calc(var(--y) - 50%)) scale(calc(0.3 + 0.7 * var(--n)), calc(0.6 + 0.4 * var(--n)));
		}
		.edge-handle {
			inset-block-start: 0;
			display: grid;
			place-items: center;
			inline-size: 18px;
			block-size: 48px;
			border: 1px solid var(--dx-accent);
			border-inline-start: 0;
			border-radius: 0 var(--dx-r) var(--dx-r) 0;
			background: var(--dx-pane-2);
			color: var(--dx-accent-ink);
			opacity: calc(var(--n) * 2 - 0.4);
			transform: translate(calc((var(--n) - 1) * 100%), calc(var(--y) - 50%));
		}
		.edge-handle :global(svg) {
			inline-size: 14px;
			block-size: 14px;
		}
		/* the sidebar is out: the strip stays, the bulge and handle go */
		.edge-glow.out .edge-bulge,
		.edge-glow.out .edge-handle {
			opacity: 0;
		}
		@keyframes edge-in {
			from {
				opacity: 0;
			}
		}
		@media (prefers-reduced-motion: reduce) {
			.edge-glow,
			.edge-glow > * {
				animation: none;
				transition: none;
			}
		}
		.shell[data-dock='full'].edge-peek .rail {
			display: flex;
			position: fixed;
			z-index: 40;
			inset-block: calc(var(--dx-gap) + 6px);
			inset-inline-start: calc(var(--dx-gap) + 6px);
			background: var(--dx-pane-2);
			border-color: var(--dx-line-2);
			box-shadow: 0 16px 40px -18px oklch(0 0 0 / 0.8);
		}
		.shell[data-dock='full'].edge-peek:not(.strip) .rail {
			inline-size: var(--rail);
		}
	}
	.main {
		min-inline-size: 0;
		min-block-size: 0;
		display: flex;
		flex-direction: column;
		gap: var(--dx-gap);
	}
	.banner:empty {
		display: none;
	}
	.screen {
		flex: 1;
		min-block-size: 0;
		position: relative;
	}
	.dock-slot {
		display: grid;
		min-inline-size: 0;
		min-block-size: 0;
	}

	/*
	 * Folded (under 1140px unless picked, or by hand): the sidebar floats over the screen's left edge as a slim
	 * rail read top to bottom: the logo, Continue, Study and Course (named under their icons, their sections in a
	 * panel beside them on hover), and at the foot search, share, your profile and Expand, icons only. Expand opens
	 * the whole sidebar. The screen takes the whole width, kept clear of the rail.
	 */
	.shell.strip {
		grid-template-columns: minmax(0, 1fr);
		grid-template-areas: 'area';
	}
	.shell.strip .area {
		padding-inline-start: 74px;
	}
	.strip .rail {
		position: fixed;
		z-index: 30;
		inset-block: calc(var(--dx-gap) + 6px);
		inset-inline-start: calc(var(--dx-gap) + 6px);
		inline-size: var(--rail);
		background: var(--dx-pane-2);
		border-color: var(--dx-line-2);
		box-shadow: 0 16px 40px -18px oklch(0 0 0 / 0.8);
	}
	/* names under the icons: only on the folded rail */
	.rail-label {
		display: none;
	}
	.folded .rail {
		inline-size: 62px;
		overflow: visible;
		padding: 14px 6px 10px;
		gap: 20px;
		align-items: stretch;
	}
	/* the logo and the tools become rows of the rail, so the tools can sit at its foot */
	.folded .head {
		display: contents;
	}
	.folded .home {
		justify-content: center;
		min-block-size: 32px;
	}
	.folded .go {
		display: grid;
		justify-items: center;
		gap: 5px;
	}
	.folded .rail-label {
		display: block;
		font-family: var(--dx-mono);
		font-size: 9.5px;
		line-height: 1;
		letter-spacing: 0;
		color: var(--dx-ink-3);
		white-space: nowrap;
	}
	.folded .go .rail-label {
		color: var(--dx-accent-ink);
	}
	.folded .mini {
		display: grid;
		gap: 10px;
		padding-block-start: 18px;
		border-block-start: 1px solid var(--dx-line);
	}
	.folded .tools {
		order: 1;
		margin-block-start: auto;
		flex-direction: column;
		align-items: stretch;
		gap: 8px;
		padding-block-start: 14px;
		border-block-start: 1px solid var(--dx-line);
	}
	.folded .places {
		display: none;
	}
	/* Expand, under the tools at the foot: the only way to the whole sidebar */
	.folded .foot {
		order: 2;
		margin-block-start: 0;
		padding-block-start: 8px;
	}
	.folded .foot .label,
	.folded .foot .hint-key {
		display: none;
	}
	/* inside a group's panel the sections read as rows again, named, without the rail's tooltips */
	.folded .fly-panel .place {
		flex-direction: row;
		justify-content: flex-start;
		gap: 10px;
		padding: 0 10px;
		min-block-size: 34px;
	}
	.folded .fly-panel .group-label {
		padding: 0 10px 4px;
	}
	.folded .place,
	.folded .tool {
		inline-size: auto;
		block-size: auto;
		display: flex;
		flex-direction: column;
		align-items: center;
		justify-content: center;
		gap: 5px;
		/* room under the name for the dither strip that marks hover and the current group */
		padding: 7px 0 11px;
		min-block-size: 0;
	}
	.folded .place:hover .rail-label,
	.folded .place.on .rail-label {
		color: var(--dx-ink);
	}
	/* folded: the profile is a small square face over its name, not a box around both */
	.folded .me {
		border-color: transparent;
		background: none;
		overflow: visible;
	}
	.folded .me .ini,
	.folded .me img {
		display: grid;
		place-items: center;
		inline-size: 24px;
		block-size: 24px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r-sm);
		background: var(--dx-sunk);
	}
	/* a name on hover, to the right of the rail */
	.folded [data-tip] {
		position: relative;
	}
	.folded [data-tip]::after {
		content: attr(data-tip);
		position: absolute;
		z-index: 40;
		inset-block-start: 50%;
		inset-inline-start: calc(100% + 12px);
		translate: 0 -50%;
		padding: 4px 8px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r-sm);
		background: var(--dx-pane-2);
		font-family: var(--dx-mono);
		font-size: 11px;
		line-height: 1.4;
		color: var(--dx-ink);
		white-space: nowrap;
		pointer-events: none;
		opacity: 0;
		transition: opacity 100ms var(--dx-ease);
	}
	.folded [data-tip]:hover::after,
	.folded [data-tip]:focus-visible::after {
		opacity: 1;
	}

	@media (max-width: 760px) {
		/* `.strip` (the folded rail) is on at this width too; the phone layout overrides it */
		.shell,
		.shell.strip {
			grid-template-columns: minmax(0, 1fr);
			grid-template-rows: auto minmax(0, 1fr) auto;
			grid-template-areas:
				'top'
				'area'
				'nav';
			padding: 0;
			gap: 0;
		}
		.top {
			grid-area: top;
			display: flex;
			align-items: center;
			gap: 4px;
			border-inline: 0;
			border-block-start: 0;
			padding: 0 6px 0 10px;
			min-block-size: 52px;
		}
		.top .begin-wrap {
			flex: none;
			flex-direction: row;
		}
		.top .begin {
			min-block-size: 40px;
			min-inline-size: 44px;
			border-radius: var(--dx-r) 0 0 var(--dx-r);
		}
		.top .choose {
			inline-size: 32px;
			block-size: auto;
			border-block-start: 0;
			border-inline-start: 1px solid color-mix(in oklch, var(--dx-accent) 35%, transparent);
			border-radius: 0 var(--dx-r) var(--dx-r) 0;
		}
		.rail {
			display: none;
		}
		/* the names on hover sit to the right of the rail's buttons: in the top bar they would hang off the screen,
		   unseen, and let the whole page slide sideways */
		.folded [data-tip]::after {
			content: none;
		}
		.area,
		.shell.strip .area {
			padding: 6px;
			grid-template-columns: minmax(0, 1fr) !important;
		}
		/* the dock: a full-screen layer over the course, under the tab bar */
		.dock-slot {
			position: fixed;
			z-index: 35;
			inset: 0 0 calc(57px + env(safe-area-inset-bottom));
		}
		.shell[data-dock='full'] .main {
			display: flex;
		}
		.tabbar {
			grid-area: nav;
			position: relative;
			z-index: 36;
			display: flex;
			padding: 0 2px env(safe-area-inset-bottom);
			border-inline: 0;
			border-block-end: 0;
		}
		.tabbar > a,
		.tabbar > button {
			flex: 1;
			display: grid;
			justify-items: center;
			align-content: center;
			gap: 3px;
			min-block-size: 56px;
			padding: 0;
			background: none;
			border: 0;
			font: inherit;
			font-family: var(--dx-mono);
			font-size: 10.5px;
			color: var(--dx-ink-3);
			text-decoration: none;
			cursor: pointer;
		}
		.tabbar :global(svg) {
			inline-size: 20px;
			block-size: 20px;
		}
		.tabbar > .on {
			color: var(--dx-ink);
		}
		.more {
			position: absolute;
			z-index: 40;
			inset-block-end: calc(100% + 6px);
			inset-inline-end: 6px;
			min-inline-size: 220px;
			padding: 4px;
			display: grid;
			gap: 1px;
			border-radius: var(--dx-r);
		}
		.more a,
		.more button {
			display: flex;
			align-items: center;
			gap: 10px;
			min-block-size: 44px;
			padding: 0 12px;
			background: none;
			border: 0;
			border-radius: var(--dx-r);
			font: inherit;
			font-size: 14px;
			color: var(--dx-ink-2);
			text-decoration: none;
			text-align: start;
			cursor: pointer;
		}
		.more a.on {
			color: var(--dx-ink);
		}
		.more :global(svg) {
			inline-size: 18px;
			block-size: 18px;
			flex: none;
		}
		.more .dx-hint {
			margin-inline-start: auto;
		}
		.more hr {
			border: 0;
			border-block-start: 1px solid var(--dx-line);
			margin: 4px 0;
		}
	}
</style>
