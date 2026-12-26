<script lang="ts">
	import { untrack } from 'svelte';
	import { dpr, grain, reducedMotion, threshold } from './dither.ts';
	import { accentHere, theme } from './theme.svelte.ts';

	/**
	 * An ordered-dither field filling its positioned parent: dense where `ramp` points, thinning away from it.
	 * `colors` sweeps left to right. `lift` (0–1) raises the density, eased, for hover and press.
	 */
	type Ramp = 'up' | 'left' | 'right' | 'center' | 'flat';
	let {
		ramp = 'up',
		from = 0,
		to = 1,
		lift = 0,
		cell = 3,
		fill = 0.72,
		colors,
		opacity = 1
	}: {
		ramp?: Ramp;
		from?: number;
		to?: number;
		lift?: number;
		/** cell pitch in CSS px */
		cell?: number;
		/** dot size as a share of the pitch */
		fill?: number;
		colors?: readonly string[];
		opacity?: number;
	} = $props();
	/** with no `colors`: the accent here (a course pane's own look on Home, else the app's) */
	const accent = accentHere();

	let el = $state<HTMLCanvasElement>();
	let w = $state(0);
	let h = $state(0);
	let shown = $state(0);

	// the lift eases toward its target (160 ms, exponential out); reduced motion jumps
	$effect(() => {
		const target = lift;
		if (reducedMotion()) {
			shown = target;
			return;
		}
		let raf = 0;
		const start = performance.now();
		const begin = untrack(() => shown);
		const step = (now: number) => {
			const t = Math.min(1, (now - start) / 160);
			shown = begin + (target - begin) * (1 - Math.pow(1 - t, 3));
			if (t < 1) raf = requestAnimationFrame(step);
		};
		raf = requestAnimationFrame(step);
		return () => cancelAnimationFrame(raf);
	});

	$effect(() => {
		const c = el;
		if (!c) return;
		const ro = new ResizeObserver(([e]) => {
			w = e.contentRect.width;
			h = e.contentRect.height;
		});
		ro.observe(c);
		return () => ro.disconnect();
	});

	function value(r: Ramp, u: number, v: number) {
		switch (r) {
			case 'up':
				return v;
			case 'left':
				return 1 - u;
			case 'right':
				return u;
			case 'center': {
				const dx = (u - 0.5) * 2;
				const dy = (v - 0.5) * 2;
				return Math.max(0, 1 - Math.sqrt(dx * dx * 0.7 + dy * dy));
			}
			default:
				return 1;
		}
	}

	/** Colours the dots already drawn: one colour, or a left-to-right sweep (source-in keeps each dot's shape). */
	function paint(c: HTMLCanvasElement, tints: readonly string[]) {
		const g = c.getContext('2d')!;
		g.globalCompositeOperation = 'source-in';
		if (tints.length > 1) {
			const grad = g.createLinearGradient(0, 0, c.width, 0);
			tints.forEach((col, i) => grad.addColorStop(i / (tints.length - 1), col));
			g.fillStyle = grad;
		} else g.fillStyle = tints[0] ?? accent();
		g.fillRect(0, 0, c.width, c.height);
		g.globalCompositeOperation = 'source-over';
	}

	// the dots: redrawn when the shape changes, coloured with whatever the colours are now
	$effect(() => {
		const c = el;
		if (!c || !w || !h) return;
		const ratio = dpr();
		const style = theme.dots;
		// fine, under 64px (controls): lit cells chosen against blue noise, since a 30px button holds only a handful of rows
		// and Bayer's 8-wide pattern repeats along it as stripes. Big fields, and anchor everywhere, keep Bayer: its
		// crosshatch reads as dither, and on anchor's gapped grid blue noise reads as speckle.
		const tiny = style === 'fine' && Math.min(w, h) < 64;
		// anchor: separate square dots with a gap, on half the cell (3 device px at the usual 3 CSS px on 2×: a 2px dot and
		// a 1px gap; never under 3 so both survive). fine: gapless; one device pixel in controls, half the cell in fields.
		const pitch =
			style === 'anchor' ? Math.max(3, Math.round(cell * ratio * 0.5)) : tiny ? 1 : Math.max(1, Math.round(Math.max(1, Math.round(cell / 2)) * ratio));
		const dot = style === 'anchor' ? Math.max(1, Math.round(pitch * fill)) : pitch;
		const W = Math.round(w * ratio);
		const H = Math.round(h * ratio);
		c.width = W;
		c.height = H;
		const g = c.getContext('2d')!;
		g.clearRect(0, 0, W, H);
		g.fillStyle = '#fff';
		const cols = Math.ceil(W / pitch);
		const rows = Math.ceil(H / pitch);
		const k = shown;
		for (let y = 0; y < rows; y++)
			for (let x = 0; x < cols; x++) {
				const base = value(ramp, (x + 0.5) / cols, (y + 0.5) / rows);
				const d = from + (to - from) * base + k * (1 - base * 0.5) * 0.6;
				const t = tiny ? grain(x, y) : threshold(x, y);
				if (d <= t) continue;
				g.fillRect(x * pitch + ((pitch - dot) >> 1), y * pitch + ((pitch - dot) >> 1), dot, dot);
			}
		untrack(() => paint(c, colors ?? [accent()]));
	});

	// a new colour only recolours the dots (the Cat tutor's rainbow does this 15 times a second)
	$effect(() => {
		const tints = colors ?? [accent()];
		const c = untrack(() => el);
		if (c && c.width) paint(c, tints);
	});
</script>

<canvas bind:this={el} aria-hidden="true" style:opacity></canvas>

<style>
	canvas {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
		pointer-events: none;
		image-rendering: pixelated;
	}
</style>
