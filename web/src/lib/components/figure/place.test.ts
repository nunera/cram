// node --test: label placement (place.ts) and the candidates figure.ts gives it
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { LEGEND, place, rectOf, type Cand, type Scene, type Want } from './place.ts';
import { DOT, draw, fit, load } from './figure.ts';
import type { View } from './sample.ts';

const empty: Scene = { w: 400, h: 300, strokes: [], axes: [], blocks: [] };
const around = (x: number, y: number): Cand[] => [
	{ x: x + 5, y: y - 5, ax: 1, ay: -1 },
	{ x: x - 5, y: y - 5, ax: -1, ay: -1 },
	{ x: x + 5, y: y + 5, ax: 1, ay: 1 },
	{ x: x - 5, y: y + 5, ax: -1, ay: 1 }
];
const want = (key: number, cands: Cand[], text = 'f', w = 40, h = 16): Want => ({ key, cands, w, h, text });
const box = (p: Map<number, number>, w: Want) => rectOf(w.cands[p.get(w.key)!], w.w, w.h);
const apart = (a: ReturnType<typeof rectOf>, b: ReturnType<typeof rectOf>) => a.x1 <= b.x0 || b.x1 <= a.x0 || a.y1 <= b.y0 || b.y1 <= a.y0;

test('two labels at the same anchor end up apart', () => {
	const a = want(0, around(200, 150));
	const b = want(1, around(200, 150));
	const p = place([a, b], empty);
	assert.notEqual(p.get(0), LEGEND);
	assert.notEqual(p.get(1), LEGEND);
	assert.ok(apart(box(p, a), box(p, b)));
});

test('a label keeps off a curve when a free spot exists', () => {
	// a line rising through the first (upper right) spot
	const scene: Scene = { ...empty, strokes: [[150, 200, 300, 50]] };
	const a = want(0, around(200, 150));
	const p = place([a], scene);
	assert.notEqual(p.get(0), 0, 'not the spot the curve runs through');
	const r = box(p, a);
	// the curve y = 350 - x misses the box: every corner on one side of it
	const side = [r.x0 + r.y0, r.x1 + r.y0, r.x0 + r.y1, r.x1 + r.y1].map((s) => Math.sign(s - 350));
	assert.ok(side.every((s) => s === side[0]));
});

test('labels stay inside the frame and off the tick labels', () => {
	const a = want(0, [{ x: 395, y: 10, ax: 1, ay: -1 }, { x: 20, y: 100, ax: 1, ay: 0 }, { x: 100, y: 100, ax: 1, ay: 0 }]);
	const p = place([a], { ...empty, blocks: [{ x0: 10, y0: 90, x1: 70, y1: 110 }] });
	assert.equal(p.get(0), 2);
});

test('overflow and long labels go to the legend', () => {
	const spot = [{ x: 200, y: 150, ax: 0, ay: 0 } as Cand];
	const p = place([want(0, spot), want(1, spot), want(2, around(50, 50), "$x^3$: $f'(0) = 0$, not an extremum")], empty);
	assert.equal(p.get(0), 0);
	assert.equal(p.get(1), LEGEND, 'no room left at its one spot');
	assert.equal(p.get(2), LEGEND, 'too long to sit on the plot');
});

test("Michael's |x| and x^3 figure: short labels sit apart and off both curves", () => {
	const m = load(
		JSON.stringify({
			x: [-1.5, 1.5],
			y: [-1.5, 1.5],
			items: [
				{ type: 'function', fn: 'abs(x)', label: '$|x|$' },
				{ type: 'function', fn: 'x^3', label: '$x^3$' },
				{ type: 'point', at: [0, 0], label: '$(0, 0)$' }
			]
		})
	);
	const f = fit(m);
	const v: View = { x0: f.x0, x1: f.x1, y0: f.y0, y1: f.y1, w: 400, h: 250 };
	const d = draw(m, v, []);
	const wants = d.labels.map((l) => want(l.key, l.cands, l.text, 30, 18));
	const p = place(wants, { w: v.w, h: v.h, strokes: d.strokes, axes: [], blocks: [] });
	for (const w of wants) assert.notEqual(p.get(w.key), LEGEND, `${w.text} found a spot`);
	const rects = wants.map((w) => box(p, w));
	for (let i = 0; i < rects.length; i++) for (let j = i + 1; j < rects.length; j++) assert.ok(apart(rects[i], rects[j]));
});

test('labels keep off open and closed dots, vlines and hlines', () => {
	const m = load(
		JSON.stringify({
			x: [-3, 7],
			y: [-5, 7],
			items: [
				{ type: 'function', fn: '1/(x-2) + 1', label: '$f$' },
				{ type: 'vline', x: 2, dashed: true, label: '$x = 2$' },
				{ type: 'hline', y: 1, dashed: true, label: '$y = 1$' },
				{ type: 'function', fn: '(x^2-4)/(x-2)', domain: [-3, 3], open: [2], closed: [-1], label: '$g$' },
				{ type: 'point', at: [5, 3], open: true, label: '$P$' }
			]
		})
	);
	const f = fit(m);
	const v: View = { x0: f.x0, x1: f.x1, y0: f.y0, y1: f.y1, w: 400, h: 250 };
	const d = draw(m, v, []);
	const dots = d.prims.flatMap((q) => (q.k === 'dot' ? [q] : []));
	assert.equal(dots.length, 3);
	for (const q of dots)
		assert.ok(
			d.strokes.some((s) => s.length === 10 && s[0] === q.x - DOT && s[1] === q.y - DOT),
			'each dot, open or closed, is an obstacle'
		);
	const wants = d.labels.map((l) => want(l.key, l.cands, l.text, 34, 18));
	assert.equal(wants.length, 5, 'vline and hline labels are placed too');
	const p = place(wants, { w: v.w, h: v.h, strokes: d.strokes, axes: [], blocks: [] });
	const rects = wants.map((w) => {
		assert.notEqual(p.get(w.key), LEGEND, `${w.text} found a spot`);
		return box(p, w);
	});
	for (let i = 0; i < rects.length; i++) for (let j = i + 1; j < rects.length; j++) assert.ok(apart(rects[i], rects[j]));
	const x2 = (2 - v.x0) / (v.x1 - v.x0) * v.w;
	const y1 = ((v.y1 - 1) / (v.y1 - v.y0)) * v.h;
	for (const r of rects) {
		assert.ok(!(r.x0 < x2 && x2 < r.x1), 'off the vline');
		assert.ok(!(r.y0 < y1 && y1 < r.y1), 'off the hline');
	}
});
