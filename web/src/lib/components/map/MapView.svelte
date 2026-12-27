<script lang="ts">
	import { untrack } from 'svelte';
	import Lock from '@lucide/svelte/icons/lock';
	import Maximize from '@lucide/svelte/icons/maximize';
	import ZoomIn from '@lucide/svelte/icons/zoom-in';
	import ZoomOut from '@lucide/svelte/icons/zoom-out';
	import Pin from '@lucide/svelte/icons/pin';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import DitherFill from '#lib/dx/DitherFill.svelte';
	import { dissolve, reducedMotion } from '#lib/dx/dither.ts';
	import { ink, theme } from '#lib/dx/theme.svelte.ts';
	import { api } from '#lib/api/client.ts';
	import { message, type CourseStore } from '#lib/api/events.svelte.ts';
	import type { Prereq, Unit, UnitStatus } from '#lib/api/bindings.ts';
	import { LEVEL_WORD, mapCells, primable } from '#lib/priming.ts';
	import { STATUS_WORD, studiesUnit, topoOrder } from '#lib/model.ts';
	import { lastSeen } from '#lib/last.svelte.ts';
	import { chapterTitle, pct } from '#lib/format.ts';
	import { perFrame } from '#lib/dx/frame.ts';
	import { watchScreenSize } from '#lib/dx/screen.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { viewTab } from '#lib/dock.svelte.ts';
	import ChatStack from './ChatStack.svelte';
	import { dockChats } from './chats.ts';
	import { NODE_H, NODE_W, computeLayout, edgePath, rankLayout, type Band } from './layout.ts';
	import { studyRoute } from './route.ts';
	import { VIEW_PAD, fitAllView, hiddenAbove, startView, topTy, type View } from './view.ts';
	import { labelSweep, moduleHues } from './hues.ts';
	import { glowCovers, glowGrid, glowPlace, type GlowGrid, type GlowJob } from './glow.ts';
	import { fillHeight, levelFill, statusFill } from './fills.ts';

	/**
	 * The unit map: a layered DAG flowing top→bottom (what unlocks first on top, arrows point down to what it unlocks),
	 * modules named in the palette's hues, each glowing in its hue behind its cards (glow.ts). A unit's chats hang from
	 * its card as one tab; the chats about no unit sit in the Course chats tray in the corner. One accent path runs from
	 * the unit you are on (You are here) to the one to
	 * study next (route.ts), or marks where to start. Scroll or drag the ground to pan, zoom with Ctrl+wheel, pinch, or
	 * the buttons; Fit frames it. Click a unit to open its page, Shift-click to select several, drag to pin it,
	 * double-click to unpin, Shift-drag from one unit to another to add a prerequisite. Edges are focusable: Delete
	 * removes one. `from` is the unit whose page you came back from: the map starts at it and marks it, its links lit.
	 */
	let { store, from, onopen }: { store: CourseStore; from: string | null; onopen: (id: string) => void } = $props();

	const g = $derived(store.graph.value!);
	let moved = $state(new Map<string, { x: number; y: number }>());
	// dagre runs only when units or prerequisites change; a drag just re-places cards on top of it
	const ranked = $derived(rankLayout(g));
	const L = $derived(computeLayout(g, moved, ranked));
	/** The box the links are drawn in. It holds while a card is in hand: a new one draws every link again, and what is
	 * carried out of it shows all the same. */
	let sheet = $state.raw(untrack(() => L.bounds));
	$effect.pre(() => {
		const { bounds } = L;
		if (!moved.size) sheet = bounds;
	});
	const stateOf = $derived(new Map(g.states.map((s) => [s.unitId, s])));
	// each chat on its unit's card, or in the Course chats tray
	const docks = $derived(dockChats(g.chats, new Set(g.units.map((u) => u.id))));
	/**
	 * You are here and what is next (route.ts): the lesson last open, the plan's lessons in its order (the unit Begin
	 * teaches first), learning order for the rest.
	 */
	const route = $derived.by(() => {
		store.plan.ensure();
		const last = lastSeen.of(store.id);
		const lesson = last?.kind === 'chat' ? g.chats.find((c) => c.id === last.chatId && c.role === 'tutor') : undefined;
		const byId = new Map(g.units.map((u) => [u.id, u]));
		const units = topoOrder(g.units, g.prereqs).map((id) => ({ id, status: stateOf.get(id)?.status ?? 'ready', startedAt: byId.get(id)?.startedAt ?? null }));
		const planned = (store.plan.value?.days ?? []).flatMap((d) => d.items.flatMap((i) => (studiesUnit(i.kind) && !i.done && i.unitId ? [i.unitId] : [])));
		return studyRoute({ units, prereqs: g.prereqs, last: lesson?.unitIds ?? [], planned });
	});
	/** The route's edges in walking order, each marked when walked against its arrow (its motion runs backwards). */
	const steps = $derived.by(() => {
		let at = route.here;
		return route.edges.map((key) => {
			const [a, b] = key.split('>');
			const back = a !== at;
			at = back ? a : b;
			return { key, a, b, back };
		});
	});
	/** One label colour per module, in the order modules first appear, so dragging units never swaps them; the first in
	 * your accent when you picked one. */
	const hues = $derived(moduleHues(L.bands.length, labelSweep(ink.sweep, theme.ownAccent ? theme.p.accent : null)));

	let viewport = $state<HTMLElement>();
	let vw = $state(0);
	let vh = $state(0);
	/** the screen scale, which the glows' dots are baked for */
	let ratio = $state(1);
	let k = $state(1);
	let tx = $state(0);
	let ty = $state(0);

	// The module glows, in their label colours drawn toward the stars' ink, are baked by a worker (glow.worker.ts) into
	// a bitmap that sits under the world, moved with it on whole device pixels and unscaled at the zoom it was baked for
	// (glowPlace), so no browser resamples (and so dims) its dots while the map is dragged; panning, zooming and the
	// zoom's glide only move and scale it. A new bake is asked for when the modules or colours change (while a card is
	// dragged, a few times a second), a moment after the zoom settles (after the glide, when there is one), and when a
	// pan has used half the bake's margin. A new bake replaces the old in the same frame, never through the glide's
	// transition.
	let glowCanvas = $state<HTMLCanvasElement>();
	let glowAt = $state<GlowGrid | null>(null);
	let glowWorker = $state<Worker | null>(null);
	/** a bake just swapped in: shown where it belongs at once, not glided there */
	let glowSwap = $state(false);
	const glowShown = $derived(glowAt && glowPlace(glowAt, { k, tx, ty }, ratio));
	$effect(() => {
		const el = glowCanvas;
		if (!el) return;
		const out = el.getContext('bitmaprenderer')!;
		const w = new Worker(new URL('./glow.worker.ts', import.meta.url), { type: 'module' });
		w.onmessage = (e: MessageEvent<{ grid: GlowGrid; bitmap: ImageBitmap }>) => {
			const { grid, bitmap } = e.data;
			// resizing clears and reallocates the canvas: only when the bake's size changed
			if (el.width !== grid.w || el.height !== grid.h) {
				el.width = grid.w;
				el.height = grid.h;
			}
			out.transferFromImageBitmap(bitmap);
			glowAt = grid;
			glowSwap = true;
			// a frame's styles are worked out after its animation frame callbacks: wait one whole frame with the glide off
			requestAnimationFrame(() => requestAnimationFrame(() => (glowSwap = false)));
		};
		glowWorker = w;
		return () => {
			w.terminate();
			glowWorker = null;
			baked = null;
		};
	});
	/** what the last bake asked for was made from, and when */
	let baked: { bands: GlowJob['bands']; paint: string; zoom: number; ratio: number; grid: GlowGrid; at: number } | null = null;
	/** a bake's colours as one string, to tell when they change */
	const paintKey = (job: Pick<GlowJob, 'colours' | 'ink'>) => [...job.colours, job.ink].join();
	/** the least time between bakes while the layout keeps changing (a card being dragged), in ms */
	const REBAKE = 150;
	$effect(() => {
		const w = glowWorker;
		if (!w || !vw || !vh) return;
		const { bands, bounds } = L;
		const paint = { colours: hues.map((h) => h.label), ink: ink.ink };
		const zoom = k;
		const r = ratio;
		const view = { x: -tx / zoom, y: -ty / zoom, w: vw / zoom, h: vh / zoom };
		const bake = () => {
			const grid = glowGrid(view, bounds, zoom, r);
			baked = { bands, paint: paintKey(paint), zoom, ratio: r, grid, at: performance.now() };
			w.postMessage({ grid, bands, ...paint } satisfies GlowJob);
		};
		if (!baked || baked.paint !== paintKey(paint) || baked.ratio !== r) return bake();
		if (baked.bands !== bands) {
			const wait = baked.at + REBAKE - performance.now();
			if (wait <= 0) return bake();
			const id = setTimeout(bake, wait);
			return () => clearTimeout(id);
		}
		if (baked.zoom !== zoom) {
			// after the zoom's glide, so the new bake never lands in the middle of it
			const id = setTimeout(bake, animate ? 420 : 160);
			return () => clearTimeout(id);
		}
		if (!glowCovers(baked.grid, view, bounds)) bake();
	});
	let touched = false;
	let animate = $state(false);
	let edgeSel = $state<string | null>(null);
	let link = $state<{ from: string; x: number; y: number } | null>(null);
	let linkError = $state<string | null>(null);

	$effect(() => {
		const el = viewport;
		if (!el) return;
		const ro = new ResizeObserver(([e]) => {
			vw = e.contentRect.width;
			vh = e.contentRect.height;
		});
		ro.observe(el);
		const stop = watchScreenSize(el, (s) => (ratio = s.ratio));
		return () => {
			ro.disconnect();
			stop();
		};
	});

	/** Where the map starts (view.ts): whole when it fits readably, else from its top, or down at the unit to look at. */
	const start = $derived.by(() => {
		if (!vw || !vh) return null;
		const first = g.states
			.filter((s) => s.status === 'learning' || s.status === 'ready')
			.map((s) => L.units.get(s.unitId))
			.filter((p) => p !== undefined)
			.sort((a, c) => a.y - c.y || a.x - c.x)[0];
		const mark = route.here ?? route.next;
		const focus = (from ? L.units.get(from) : undefined) ?? (mark ? L.units.get(mark) : undefined) ?? first ?? null;
		return startView(L.bounds, vw, vh, focus, { w: NODE_W, h: NODE_H });
	});
	function frame(v: View, smooth = true) {
		animate = smooth && !reducedMotion();
		k = v.k;
		tx = v.tx;
		ty = v.ty;
	}
	/** Explicit Fit action: zoom out as far as needed to show every card at once. */
	function fitAll() {
		if (vw && vh) frame(fitAllView(L.bounds, vw, vh));
	}
	// rows above the top edge: the map says so, and the cue takes you up
	const above = $derived(g.units.length > 0 && hiddenAbove(L.bounds, k, ty));
	function toTop() {
		touched = true;
		animate = !reducedMotion();
		ty = topTy(L.bounds, k);
	}
	/** how long a new size must last before the map is framed for it, in ms */
	const SETTLE = 120;
	let framedFor = '';
	// frame the map when it first appears and as it grows, until the learner moves it; at a new size once that settles, so
	// the map holds still while the dock's edge or the window's is dragged
	$effect(() => {
		const v = start;
		const smooth = g.units.length > 0;
		if (!v || touched) return;
		const size = `${vw} ${vh}`;
		const settled = !framedFor || framedFor === size;
		framedFor = size;
		if (settled) return frame(v, smooth);
		const id = setTimeout(() => frame(v, smooth), SETTLE);
		return () => clearTimeout(id);
	});

	function zoomAt(f: number, cx = vw / 2, cy = vh / 2) {
		touched = true;
		const nk = Math.max(0.25, Math.min(2.5, k * f));
		tx = cx - ((cx - tx) * nk) / k;
		ty = cy - ((cy - ty) * nk) / k;
		k = nk;
	}

	function wheel(e: WheelEvent) {
		e.preventDefault();
		animate = false;
		const r = viewport!.getBoundingClientRect();
		if (e.ctrlKey || e.metaKey) zoomAt(Math.exp(-e.deltaY * 0.0022), e.clientX - r.left, e.clientY - r.top);
		else {
			touched = true;
			tx -= e.deltaX;
			ty -= e.deltaY;
		}
	}

	// ── pointers: ground pans (two fingers pinch), units drag / link / click ──
	const pointers = new Map<number, { x: number; y: number }>();
	let pan: { x: number; y: number; tx: number; ty: number } | null = null;
	let pinch: { d: number; k: number; cx: number; cy: number } | null = null;
	let drag: { id: string; sx: number; sy: number; ox: number; oy: number; moved: boolean; shift: boolean; pointer: number } | null = null;

	function toWorld(cx: number, cy: number) {
		const r = viewport!.getBoundingClientRect();
		return { x: (cx - r.left - tx) / k, y: (cy - r.top - ty) / k };
	}

	function groundDown(e: PointerEvent) {
		if ((e.target as HTMLElement).closest('[data-unit], [data-chat], [data-edge], .tools')) return;
		animate = false;
		pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
		viewport!.setPointerCapture(e.pointerId);
		if (pointers.size === 2) {
			const [a, b] = [...pointers.values()];
			const r = viewport!.getBoundingClientRect();
			pinch = { d: Math.hypot(a.x - b.x, a.y - b.y), k, cx: (a.x + b.x) / 2 - r.left, cy: (a.y + b.y) / 2 - r.top };
			pan = null;
		} else {
			pan = { x: e.clientX, y: e.clientY, tx, ty };
			edgeSel = null;
		}
	}
	const follow = perFrame(() => {
		if (pinch && pointers.size === 2) {
			const [a, b] = [...pointers.values()];
			const d = Math.hypot(a.x - b.x, a.y - b.y);
			zoomAt((pinch.k * d) / pinch.d / k, pinch.cx, pinch.cy);
		} else if (pan) {
			const [p] = pointers.values();
			touched = true;
			tx = pan.tx + p.x - pan.x;
			ty = pan.ty + p.y - pan.y;
		}
	});
	function groundMove(e: PointerEvent) {
		if (!pointers.has(e.pointerId)) return;
		pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
		follow();
	}
	function groundUp(e: PointerEvent) {
		if (!pointers.has(e.pointerId)) return;
		follow.flush();
		pointers.delete(e.pointerId);
		if (pointers.size < 2) pinch = null;
		if (!pointers.size) pan = null;
	}

	function unitDown(e: PointerEvent, id: string) {
		if (e.button !== 0) return;
		e.stopPropagation();
		const p = L.units.get(id)!;
		drag = { id, sx: e.clientX, sy: e.clientY, ox: p.x, oy: p.y, moved: false, shift: e.shiftKey, pointer: e.pointerId };
		(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
	}
	/** the card in hand (or the link drawn from it) at the pointer */
	const carry = perFrame((x: number, y: number) => {
		if (!drag) return;
		if (drag.shift) {
			const w = toWorld(x, y);
			link = { from: drag.id, x: w.x, y: w.y };
		} else {
			moved.set(drag.id, { x: drag.ox + (x - drag.sx) / k, y: drag.oy + (y - drag.sy) / k });
			moved = new Map(moved);
		}
	});
	function unitMove(e: PointerEvent) {
		if (!drag || e.pointerId !== drag.pointer) return;
		if (!drag.moved && Math.hypot(e.clientX - drag.sx, e.clientY - drag.sy) < 5) return;
		drag.moved = true;
		// arranged by hand: a card carried past the map's edge must not have the map framed anew under it
		if (!drag.shift) touched = true;
		carry(e.clientX, e.clientY);
	}
	$effect(() => () => {
		follow.stop();
		carry.stop();
	});
	async function unitUp(e: PointerEvent) {
		if (!drag || e.pointerId !== drag.pointer) return;
		carry.flush();
		const d = drag;
		drag = null;
		if (!d.moved) {
			if (d.shift) toggle(d.id);
			else onopen(d.id);
			return;
		}
		if (d.shift) {
			link = null;
			const hit = document.elementsFromPoint(e.clientX, e.clientY).map((el) => (el as HTMLElement).closest<HTMLElement>('[data-unit]')).find((el) => el && el.dataset.unit !== d.id);
			const to = hit?.dataset.unit;
			if (to) await connect({ from: d.id, to });
			return;
		}
		const pos = moved.get(d.id);
		if (!pos) return;
		try {
			const u = await api.patchUnit(d.id, { pos });
			const i = g.units.findIndex((x) => x.id === d.id);
			if (i >= 0) g.units[i] = u;
		} catch (err) {
			ui.say(`Couldn’t pin it there: ${message(err)}`);
		} finally {
			moved.delete(d.id);
			moved = new Map(moved);
		}
	}
	async function unpin(id: string) {
		const u = g.units.find((x) => x.id === id);
		if (!u?.pos) return;
		const before = u.pos;
		u.pos = null;
		try {
			await api.patchUnit(id, { clearPos: true });
		} catch (err) {
			u.pos = before;
			ui.say(`Couldn’t unpin it: ${message(err)}`);
		}
	}

	function toggle(id: string) {
		ui.selected = ui.selected.includes(id) ? ui.selected.filter((x) => x !== id) : [...ui.selected, id];
	}

	async function connect(p: Prereq) {
		if (g.prereqs.some((x) => x.from === p.from && x.to === p.to)) return;
		linkError = null;
		g.prereqs.push(p);
		try {
			await api.addPrereq(p);
		} catch (err) {
			const i = g.prereqs.findIndex((x) => x.from === p.from && x.to === p.to);
			if (i >= 0) g.prereqs.splice(i, 1);
			linkError = message(err);
		}
	}
	async function disconnect(p: Prereq) {
		const i = g.prereqs.findIndex((x) => x.from === p.from && x.to === p.to);
		if (i < 0) return;
		g.prereqs.splice(i, 1);
		edgeSel = null;
		try {
			await api.removePrereq(p);
		} catch (err) {
			g.prereqs.push(p);
			ui.say(`Couldn’t remove that link: ${message(err)}`);
		}
	}

	function unitKey(e: KeyboardEvent, id: string) {
		if (e.key === 'Enter' || e.key === ' ') {
			e.preventDefault();
			if (e.shiftKey) toggle(id);
			else onopen(id);
		}
	}
	/** Arrow keys nudge, Page Up/Down scroll most of a screen, Home/End jump to the map's top/bottom. */
	const PAN: Record<string, [number, number]> = { ArrowUp: [0, 80], ArrowDown: [0, -80], ArrowLeft: [80, 0], ArrowRight: [-80, 0] };
	function viewKey(e: KeyboardEvent) {
		const t = e.target as HTMLElement;
		if (/^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName)) return;
		if (e.key === '+' || e.key === '=') zoomAt(1.2);
		else if (e.key === '-') zoomAt(1 / 1.2);
		else if (e.key === '0') {
			touched = false;
			fitAll();
		}
		else if (e.key in PAN || e.key === 'PageUp' || e.key === 'PageDown' || e.key === 'Home' || e.key === 'End') {
			e.preventDefault();
			touched = true;
			animate = !(e.key in PAN) && !reducedMotion();
			const b = L.bounds;
			if (e.key in PAN) {
				tx += PAN[e.key][0];
				ty += PAN[e.key][1];
			} else if (e.key === 'Home') ty = topTy(b, k);
			else if (e.key === 'End') ty = vh - VIEW_PAD.bottom - (b.y + b.h) * k;
			else ty += (e.key === 'PageUp' ? 1 : -1) * vh * 0.8;
		} else if (e.key === 'Escape') {
			ui.selected = [];
			edgeSel = null;
		} else if ((e.key === 'Delete' || e.key === 'Backspace') && edgeSel) {
			e.preventDefault();
			const [from, to] = edgeSel.split('>');
			void disconnect({ from, to });
		}
	}

	const title = (id: string) => g.units.find((u) => u.id === id)?.title ?? '';
	const builderBusy = $derived(g.chats.some((c) => c.role === 'builder' && c.status === 'working'));
	/** Some of it is known: only what was missed is left to learn. */
	const refresher = (u: Unit, s: UnitStatus | undefined) => primable(g.course) && u.prior?.level === 'partial' && !u.testedOut && s !== 'mastered' && s !== 'fading';
	/**
	 * While Find what you know is on screen in the dock, the map colours its units by what the session thinks so far:
	 * known in the accent, some of it in a sparser accent (fills.ts), new left plain, the one being asked marked; units
	 * outside it fade back, and the route steps aside.
	 */
	const cells = $derived(mapCells(store.priming.value, ui.dock.isOpen(store.id) && ui.dock.at(store.id).active === viewTab('priming')));
	const hereId = $derived(cells ? null : route.here);
	const nextId = $derived(cells ? null : route.next);

	/** The links as drawn, `held` by a card in hand. */
	type Link = { p: Prereq; key: string; d: string; held: boolean };
	const held = (a: string, b: string) => moved.has(a) || moved.has(b);
	/** a module with a card in hand: its name sits over its topmost card */
	const carried = (b: Band) => moved.size > 0 && b.units.some((u) => moved.has(u.id));
	const links = $derived(
		g.prereqs.flatMap((p): Link[] => {
			const a = L.units.get(p.from);
			const b = L.units.get(p.to);
			const key = `${p.from}>${p.to}`;
			return a && b ? [{ p, key, d: edgePath(a, b, L.ports.get(key)), held: held(p.from, p.to) }] : [];
		})
	);
	/** The way from where you are to what is next, over the links it walks (or straight, with none between). */
	type Walk = { key: string; d: string; back: boolean; direct: boolean; held: boolean };
	const way = $derived.by((): Walk[] => {
		if (!hereId || !nextId) return [];
		const walks = steps.flatMap((s): Walk[] => {
			const a = L.units.get(s.a);
			const b = L.units.get(s.b);
			return a && b ? [{ key: s.key, d: edgePath(a, b, L.ports.get(s.key)), back: s.back, direct: false, held: held(s.a, s.b) }] : [];
		});
		const h = L.units.get(hereId);
		const n = L.units.get(nextId);
		if (route.direct && h && n) walks.push({ key: 'direct', d: h.y <= n.y ? edgePath(h, n) : edgePath(n, h), back: h.y > n.y, direct: true, held: held(hereId, nextId) });
		return walks;
	});
</script>

{#snippet named(b: Band, i: number)}
	<text class="module" x={b.label.x} y={b.label.y} style:fill={hues[i].label}>{chapterTitle(b.module)}</text>
{/snippet}
{#snippet drawn({ p, key, d }: Link)}
	{@const hot = edgeSel === key || from === p.from || from === p.to}
	<path class="edge" class:hot {d} marker-end={hot ? 'url(#arrow-on)' : 'url(#arrow)'} />
{/snippet}
{#snippet walked({ d, back, direct }: Walk)}
	<path class="route-halo" {d} />
	<path class="route" class:direct {d} />
	<path class="route-flow" class:back {d} />
{/snippet}

<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
	class="map"
	bind:this={viewport}
	onwheel={wheel}
	onpointerdown={groundDown}
	onpointermove={groundMove}
	onpointerup={groundUp}
	onpointercancel={groundUp}
	onkeydown={viewKey}
	role="application"
	aria-label="Unit map, prerequisites above what they unlock. Tab through units; Enter opens one, Shift+Enter selects it. Arrow keys and Page Up/Down scroll, plus and minus zoom, 0 fits."
	tabindex="0"
>
	<div
		class="glow"
		class:animate={animate && !glowSwap}
		aria-hidden="true"
		style:transform={glowShown ? `translate(${glowShown.x}px, ${glowShown.y}px) scale(${glowShown.scale})` : undefined}
	>
		<canvas bind:this={glowCanvas} style:width={`${glowShown?.w ?? 0}px`} style:height={`${glowShown?.h ?? 0}px`}></canvas>
	</div>
	<!-- a card in hand takes its links and its module's name along, and a new link is drawn from it, on a sheet of their own the
	     size of the view: they alone are drawn again as it moves, where the whole map's lines would be -->
	{#if moved.size || link}
		<svg class="carried" aria-hidden="true">
			<g transform={`translate(${tx} ${ty}) scale(${k})`}>
				{#each L.bands as b, i (b.module)}{#if carried(b)}{@render named(b, i)}{/if}{/each}
				{#each links as l (l.key)}{#if l.held}{@render drawn(l)}{/if}{/each}
				{#each way as w (w.key)}{#if w.held}{@render walked(w)}{/if}{/each}
				{#if link}
					{@const a = L.units.get(link.from)}
					{#if a}<line class="linking" x1={a.x} y1={a.y + NODE_H / 2} x2={link.x} y2={link.y} />{/if}
				{/if}
			</g>
		</svg>
	{/if}
	<div class="world" class:animate style:transform={`translate(${tx}px, ${ty}px) scale(${k})`}>
		<svg class="lines" style:left={`${sheet.x - 40}px`} style:top={`${sheet.y - 40}px`} width={sheet.w + 80} height={sheet.h + 80} viewBox={`${sheet.x - 40} ${sheet.y - 40} ${sheet.w + 80} ${sheet.h + 80}`}>
			<defs>
				<marker id="arrow" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="8" markerHeight="8" orient="auto"><path d="M0,0 L8,4 L0,8 z" class="head" /></marker>
				<marker id="arrow-on" viewBox="0 0 8 8" refX="7" refY="4" markerWidth="8" markerHeight="8" orient="auto"><path d="M0,0 L8,4 L0,8 z" class="head on" /></marker>
			</defs>
			{#each L.bands as b, i (b.module)}{#if !carried(b)}{@render named(b, i)}{/if}{/each}
			{#each links as l (l.key)}
				{#if !l.held}
					{@const { p, key, d } = l}
					{@render drawn(l)}
					<path
						class="hit"
						data-edge={key}
						{d}
						role="button"
						tabindex="0"
						aria-label={`${title(p.from)} comes before ${title(p.to)}. Delete removes this link.`}
						aria-pressed={edgeSel === key}
						onpointerdown={(e) => {
							e.stopPropagation();
							edgeSel = key;
						}}
						onfocus={() => (edgeSel = key)}
						onkeydown={(e) => {
							if (e.key === 'Delete' || e.key === 'Backspace') {
								e.preventDefault();
								e.stopPropagation();
								void disconnect(p);
							}
						}}
					/>
				{/if}
			{/each}
			{#each way as w (w.key)}{#if !w.held}{@render walked(w)}{/if}{/each}
		</svg>

		{#each g.units as u (u.id)}
			{@const p = L.units.get(u.id)}
			{@const s = stateOf.get(u.id)}
			{@const refresh = refresher(u, s?.status)}
			{@const c = cells?.get(u.id)}
			{#if p}
				<div
					class="unit {c ? `prime ${c.asking ? 'asking' : (c.level ?? 'unknown')}` : (s?.status ?? 'ready')}"
					class:knew={!cells && s?.status === 'known'}
					class:refresh={!cells && refresh}
					class:outside={!!cells && !c}
					class:from={from === u.id}
					class:here={hereId === u.id}
					class:next={nextId === u.id}
					class:picked={ui.selected.includes(u.id)}
					class:dragging={moved.has(u.id)}
					data-unit={u.id}
					style:left={`${p.x - NODE_W / 2}px`}
					style:top={`${p.y - NODE_H / 2}px`}
					style:width={`${NODE_W}px`}
					style:height={`${NODE_H}px`}
					role="button"
					tabindex="0"
					aria-pressed={ui.selected.includes(u.id)}
					aria-label={c
						? `${u.title}: ${c.asking ? 'being asked now' : c.level ? LEVEL_WORD[c.level] : 'not known yet'}${c.inferred ? ', from your other answers' : ''}`
						: `${u.title}: ${hereId === u.id ? 'you are here, ' : nextId === u.id ? (hereId ? 'next, ' : 'start here, ') : ''}${s ? STATUS_WORD[s.status] : 'Ready'}${s?.status === 'known' ? ', nothing left to learn, Prove it pending' : refresh ? ', refresher only' : ''}, mastery ${pct(s?.mastery ?? 0)}${s?.cardsDue ? ', cards ready to review' : ''}`}
					onpointerdown={(e) => unitDown(e, u.id)}
					onpointermove={unitMove}
					onpointerup={unitUp}
					ondblclick={() => unpin(u.id)}
					onkeydown={(e) => unitKey(e, u.id)}
					in:dissolve={{ duration: 420, dot: 3 }}
				>
					{#if c}
						{@const f = levelFill(c.level)}
						{#if f}
							<div class="level" style:block-size="100%">
								<DitherFill ramp="up" from={0.06} to={f.to} cell={3} colors={[ink[f.ink]]} opacity={c.inferred ? 0.26 : 0.44} />
							</div>
						{/if}
					{:else}
						{@const f = statusFill(s?.status)}
						<div class="level" style:block-size={`${Math.round(fillHeight(s) * 100)}%`}>
							<DitherFill ramp="up" from={0.06} to={f.to} cell={3} colors={[ink[f.ink]]} opacity={0.42} />
						</div>
					{/if}
					<div class="body">
						<span class="status dx-label">
							{#if c}
								{c.asking ? 'asking now' : c.level ? LEVEL_WORD[c.level] : 'not yet'}{c.inferred && !c.asking ? ' · inferred' : ''}
							{:else}
								{#if s?.status === 'locked'}<Lock size={11} aria-hidden="true" />{/if}
								{s ? STATUS_WORD[s.status] : 'Ready'}
								{#if refresh}<span class="mark">· refresher</span>{/if}
							{/if}
							{#if u.pos}<Pin size={10} aria-label="Pinned" />{/if}
						</span>
						<span class="title">{u.title}</span>
					</div>
					{#if s?.cardsDue && !cells}<span class="due" title="Cards ready to review" aria-hidden="true"></span>{/if}
				</div>
			{/if}
		{/each}

		<!-- a unit's chats hang from its card's bottom edge and move with it -->
		{#each docks.byUnit as [uid, chats] (uid)}
			{@const p = L.units.get(uid)}
			{#if p}
				<div class="tab" style:left={`${p.x - NODE_W / 2 + 10}px`} style:top={`${p.y + NODE_H / 2}px`} in:dissolve={{ duration: 300 }}>
					<ChatStack {chats} courseId={store.id} zoom={k} />
				</div>
			{/if}
		{/each}

		<!-- where you are and what is next, on their cards -->
		{#each [hereId, nextId] as id, i (i)}
			{@const p = id ? L.units.get(id) : undefined}
			{#if p}
				<span class="pin" class:next={i === 1} style:left={`${p.x + NODE_W / 2 - 10}px`} style:top={`${p.y - NODE_H / 2}px`} aria-hidden="true">
					{i === 0 ? 'You are here' : hereId ? 'Next' : 'Start here'}
				</span>
			{/if}
		{/each}
	</div>

	{#if above}
		<button type="button" class="above dx-pane dx-dith" class:low={vw < 760} title="Back to the top of the map (Home)" onpointerdown={(e) => e.stopPropagation()} onclick={toTop} transition:dissolve={{ duration: 160 }}>
			<ArrowUp aria-hidden="true" />More above
		</button>
	{/if}

	<div class="tools dx-pane" role="toolbar" aria-label="Map view">
		<button type="button" class="dx-icon" aria-label="Zoom in" title="Zoom in (+)" onclick={() => zoomAt(1.2)}><ZoomIn /></button>
		<button type="button" class="dx-icon" aria-label="Zoom out" title="Zoom out (−)" onclick={() => zoomAt(1 / 1.2)}><ZoomOut /></button>
		<button type="button" class="dx-icon" aria-label="Fit all cards" title="Fit all cards (0)" onclick={() => ((touched = false), fitAll())}><Maximize /></button>
	</div>

	<!-- the map's foot: the chats about no unit in their own tray -->
	{#if docks.course.length}
		<div class="foot">
			<ChatStack chats={docks.course} courseId={store.id} tray />
		</div>
	{/if}

	{#if linkError}
		<div class="link-error dx-error" role="alert" transition:dissolve={{ duration: 160 }}>
			<span>{linkError}</span>
			<button type="button" class="dx-link" onclick={() => (linkError = null)}>OK</button>
		</div>
	{/if}
	{#if builderBusy}<p class="building dx-label" aria-live="polite">The builder is adding units…</p>{/if}
</div>

<style>
	.map {
		position: absolute;
		inset: 0;
		overflow: hidden;
		touch-action: none;
		cursor: grab;
		outline: none;
		user-select: none;
	}
	.map:active {
		cursor: grabbing;
	}
	.map:focus-visible {
		box-shadow: inset 0 0 0 1px var(--dx-accent-ink);
	}
	.world {
		position: absolute;
		inset-block-start: 0;
		inset-inline-start: 0;
		transform-origin: 0 0;
		will-change: transform;
	}
	.world.animate,
	.glow.animate {
		transition: transform 380ms var(--dx-ease);
	}
	.lines {
		position: absolute;
		overflow: visible;
	}
	.carried {
		position: absolute;
		inset: 0;
		inline-size: 100%;
		block-size: 100%;
		pointer-events: none;
		will-change: transform;
	}
	.glow {
		position: absolute;
		inset-block-start: 0;
		inset-inline-start: 0;
		transform-origin: 0 0;
		pointer-events: none;
	}
	.glow canvas {
		display: block;
		image-rendering: pixelated;
	}
	.module {
		font-family: var(--dx-sans);
		font-weight: 500;
		font-size: 13px;
		opacity: 0.85;
	}
	.edge {
		fill: none;
		stroke: var(--dx-line-3);
		stroke-width: 1.25;
	}
	.edge.hot {
		stroke: var(--dx-accent-ink);
		stroke-width: 1.5;
	}
	.head {
		fill: var(--dx-line-3);
	}
	.head.on {
		fill: var(--dx-accent-ink);
	}
	.hit {
		fill: none;
		stroke: transparent;
		stroke-width: 14;
		cursor: pointer;
		outline: none;
		pointer-events: stroke;
	}
	.hit:focus-visible,
	.hit[aria-pressed='true'] {
		stroke: color-mix(in oklch, var(--dx-accent) 25%, transparent);
	}
	/* the way from you are here to next: a soft halo, the accent line, and dots flowing along it toward next */
	.route-halo,
	.route,
	.route-flow {
		fill: none;
		stroke-linecap: round;
		pointer-events: none;
	}
	.route-halo {
		stroke: color-mix(in oklch, var(--dx-accent) 22%, transparent);
		stroke-width: 11;
	}
	.route {
		stroke: var(--dx-accent);
		stroke-width: 3;
	}
	.route.direct {
		stroke-dasharray: 8 6;
	}
	.route-flow {
		stroke: var(--dx-accent-ink);
		stroke-width: 3;
		stroke-dasharray: 2 22;
		/* a pixel at a time: the map is drawn again at each step, and between pixels there is nothing to see */
		animation: route-flow 1.4s steps(24) infinite;
	}
	.route-flow.back {
		animation-direction: reverse;
	}
	/* the dots rest while the map or a card is dragged: each of their steps draws the map again */
	.map:active .route-flow {
		animation-play-state: paused;
	}
	@keyframes route-flow {
		to {
			stroke-dashoffset: -24;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.route-flow {
			animation: none;
		}
	}
	.linking {
		stroke: var(--dx-accent);
		stroke-width: 1.5;
		stroke-dasharray: 4 3;
	}
	.unit {
		position: absolute;
		isolation: isolate;
		overflow: hidden;
		background: var(--dx-pane-full);
		border: 1px solid var(--dx-line-2);
		cursor: pointer;
		outline: none;
		transition:
			border-color 160ms var(--dx-ease),
			opacity 160ms var(--dx-ease);
	}
	.unit:hover {
		border-color: var(--dx-line-3);
	}
	.unit:focus-visible {
		outline: 1px solid var(--dx-accent-ink);
		outline-offset: 2px;
	}
	.unit.ready {
		border-color: var(--dx-accent);
	}
	.unit.locked {
		opacity: 0.5;
		background: var(--dx-sunk);
	}
	.unit.fading {
		border-color: color-mix(in oklch, var(--dx-a2) 60%, transparent);
	}
	.unit.from {
		border-color: var(--dx-ink);
		box-shadow: 0 0 0 1px var(--dx-ink);
	}
	.unit.here {
		border-color: var(--dx-accent);
		box-shadow:
			0 0 0 2px var(--dx-accent),
			0 0 28px -6px var(--dx-accent);
	}
	.unit.next {
		border-color: var(--dx-accent);
		box-shadow: 0 0 0 1px var(--dx-accent);
	}
	/* You are here / Next / Start here, on the card's top edge at its right */
	.pin {
		position: absolute;
		z-index: 3;
		transform: translate(-100%, -50%);
		padding: 4px 8px;
		border: 1px solid var(--dx-accent);
		border-radius: var(--dx-r-sm);
		background: var(--dx-accent);
		color: var(--dx-ground);
		font: 600 11px / 1 var(--dx-mono);
		white-space: nowrap;
		pointer-events: none;
	}
	.pin.next {
		background: var(--dx-pane-solid);
		color: var(--dx-accent-ink);
	}
	.unit.picked {
		outline: 1px dashed var(--dx-ink);
		outline-offset: 4px;
	}
	/* in hand: a layer of its own, which moves without the map being drawn again */
	.unit.dragging {
		cursor: grabbing;
		box-shadow: 0 16px 36px -12px oklch(0 0 0 / 0.7);
		z-index: 2;
		will-change: transform;
	}
	/* known, not proven yet */
	.unit.knew {
		border-style: dashed;
		border-color: var(--dx-accent);
	}
	.knew .status {
		color: var(--dx-accent-ink);
	}
	.refresh .mark {
		color: color-mix(in oklab, var(--dx-accent-ink) 70%, var(--dx-ink-2));
	}
	/* Find what you know, running in the dock */
	.unit.prime.known {
		border-color: var(--dx-accent);
	}
	/* some of it: the accent at half strength, like its fill */
	.unit.prime.partial {
		border-color: color-mix(in oklab, var(--dx-accent) 55%, var(--dx-line-2));
	}
	.unit.prime.new {
		border-color: var(--dx-line-2);
	}
	.unit.prime.unknown {
		border-style: dashed;
	}
	.unit.prime.unknown .title {
		color: var(--dx-ink-2);
	}
	.unit.prime.asking {
		border-color: var(--dx-ink);
		box-shadow: 0 0 0 1px var(--dx-ink);
	}
	.unit.outside {
		opacity: 0.35;
	}
	.level {
		position: absolute;
		inset-inline: 0;
		inset-block-end: 0;
		z-index: -1;
	}
	.body {
		display: grid;
		gap: 4px;
		padding: 10px 12px;
	}
	.status {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		font-size: 13px;
	}
	.mastered .status {
		color: var(--dx-accent-ink);
	}
	.fading .status {
		color: var(--dx-a2);
	}
	.learning .status {
		color: color-mix(in oklab, var(--dx-accent-ink) 70%, var(--dx-ink-2));
	}
	.title {
		font-size: 15.5px;
		line-height: 1.3;
		font-weight: 550;
		color: var(--dx-ink);
		display: -webkit-box;
		-webkit-line-clamp: 3;
		line-clamp: 3;
		-webkit-box-orient: vertical;
		overflow: hidden;
		text-shadow: 0 1px 2px oklch(0 0 0 / 0.7);
	}
	.due {
		position: absolute;
		inset-block-start: 8px;
		inset-inline-end: 8px;
		inline-size: 7px;
		block-size: 7px;
		background: var(--dx-accent-ink);
	}
	/* under a You are here / Next pin: the bottom corner */
	.unit.here .due,
	.unit.next .due {
		inset-block: auto 8px;
	}
	/* a card's chats, hanging from its bottom edge; over later cards when their list opens */
	.tab {
		position: absolute;
		z-index: 3;
	}
	.tab:hover,
	.tab:focus-within {
		z-index: 5;
	}
	/* rows hidden above the top edge: a quiet cue at the top, under the corner actions when the map is narrow */
	.above {
		position: absolute;
		inset-block-start: 12px;
		inset-inline-start: 50%;
		translate: -50% 0;
		display: inline-flex;
		align-items: center;
		gap: 6px;
		block-size: 28px;
		padding: 0 10px;
		border-radius: var(--dx-r);
		font: 400 11.5px / 1 var(--dx-mono);
		color: var(--dx-ink-2);
		background-color: var(--dx-pane-2);
		cursor: pointer;
	}
	.above.low {
		inset-block-start: 52px;
	}
	.above:hover {
		color: var(--dx-ink);
	}
	.above :global(svg) {
		inline-size: 13px;
		block-size: 13px;
	}
	.tools {
		position: absolute;
		inset-block-end: 10px;
		inset-inline-end: 10px;
		display: flex;
		padding: 2px;
	}
	.foot {
		position: absolute;
		inset-block-end: 10px;
		inset-inline-start: 10px;
		inset-inline-end: 140px;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px 16px;
		pointer-events: none;
	}
	.foot > :global(*) {
		pointer-events: auto;
	}
	.link-error {
		position: absolute;
		inset-block-start: 12px;
		inset-inline: 12px;
		margin-inline: auto;
		max-inline-size: 520px;
	}
	.building {
		position: absolute;
		inset-block-start: 12px;
		inset-inline-start: 14px;
		color: var(--dx-accent-ink);
	}
	@media (max-width: 760px) {
		.foot {
			inset-block-end: 58px;
		}
	}
</style>
