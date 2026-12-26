<script lang="ts" module>
	/** spiral: an agent working; pulse: thinking; scan: reading sources; breathe: syncing. */
	export type LoaderKind = 'spiral' | 'pulse' | 'scan' | 'orbit' | 'breathe';
</script>

<script lang="ts">
	import { dpr, reducedMotion } from './dither.ts';
	import { ink } from './theme.svelte.ts';

	/** A 5×5 dot-matrix loader drawn on a canvas; still with reduced motion and off-screen. */
	let { kind = 'spiral', size = 20, color, label = 'Working' }: { kind?: LoaderKind; size?: number; /** the palette's accent when not given */ color?: string; label?: string } = $props();

	const N = 5;
	const B4 = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
	const spiralOrder = (() => {
		const order: number[] = [];
		let top = 0,
			left = 0,
			bottom = N - 1,
			right = N - 1;
		while (top <= bottom && left <= right) {
			for (let x = left; x <= right; x++) order.push(top * N + x);
			top++;
			for (let y = top; y <= bottom; y++) order.push(y * N + right);
			right--;
			for (let x = right; x >= left && top <= bottom; x--) order.push(bottom * N + x);
			bottom--;
			for (let y = bottom; y >= top && left <= right; y--) order.push(y * N + left);
			left++;
		}
		return order;
	})();
	const ring = [0, 1, 2, 3, 4, 9, 14, 19, 24, 23, 22, 21, 20, 15, 10, 5];

	function frame(k: LoaderKind, t: number): number[] {
		const out = new Array<number>(N * N).fill(0);
		switch (k) {
			case 'spiral': {
				const head = (t * 14) % 25;
				spiralOrder.forEach((cell, i) => (out[cell] = Math.max(0, 1 - ((head - i + 25) % 25) / 7)));
				break;
			}
			case 'pulse':
				for (let y = 0; y < N; y++)
					for (let x = 0; x < N; x++) {
						const d = Math.hypot(x - 2, y - 2);
						out[y * N + x] = Math.max(0, Math.cos((d - ((t * 2.6) % 4)) * 1.6)) ** 2;
					}
				break;
			case 'scan': {
				const p = (t * 3) % 8;
				const row = p < 4 ? p : 8 - p;
				for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) out[y * N + x] = Math.max(0, 1 - Math.abs(y - row) * 0.7);
				break;
			}
			case 'orbit': {
				const a = (t * 10) % 16;
				const b = (a + 8) % 16;
				ring.forEach((cell, i) => {
					const da = (a - i + 16) % 16;
					const db = (b - i + 16) % 16;
					out[cell] = Math.max(0, 1 - Math.min(da, db) / 4);
				});
				out[12] = 0.5 + 0.5 * Math.sin(t * 4);
				break;
			}
			case 'breathe': {
				const level = (Math.sin(t * 2.2) + 1) / 2;
				for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) out[y * N + x] = (B4[(y % 4) * 4 + (x % 4)] + 0.5) / 16 < level ? 1 : 0;
				break;
			}
		}
		return out;
	}

	let el = $state<HTMLCanvasElement>();

	$effect(() => {
		const c = el;
		if (!c) return;
		const ratio = dpr();
		const W = Math.round(size * ratio);
		c.width = W;
		c.height = W;
		const g = c.getContext('2d')!;
		const pitch = W / N;
		const r = Math.max(1, pitch * 0.34);
		const draw = (t: number) => {
			g.clearRect(0, 0, W, W);
			const f = frame(kind, t);
			for (let i = 0; i < f.length; i++) {
				const x = (i % N) * pitch + pitch / 2;
				const y = Math.floor(i / N) * pitch + pitch / 2;
				g.globalAlpha = 0.14 + 0.86 * f[i];
				g.fillStyle = f[i] > 0.05 ? (color ?? ink.accent) : ink.faint;
				g.beginPath();
				g.arc(x, y, r, 0, Math.PI * 2);
				g.fill();
			}
		};
		if (reducedMotion()) {
			draw(0.7);
			return;
		}
		let raf = 0;
		let visible = true;
		const loop = (now: number) => {
			draw(now / 1000);
			if (visible) raf = requestAnimationFrame(loop);
		};
		const io = new IntersectionObserver(([e]) => {
			visible = e.isIntersecting;
			cancelAnimationFrame(raf);
			if (visible) raf = requestAnimationFrame(loop);
		});
		io.observe(c);
		return () => {
			io.disconnect();
			cancelAnimationFrame(raf);
		};
	});
</script>

<span class="loader" role="img" aria-label={label}><canvas bind:this={el} aria-hidden="true" style:width={`${size}px`} style:height={`${size}px`}></canvas></span>

<style>
	.loader {
		display: inline-flex;
		vertical-align: middle;
		flex: none;
	}
</style>
