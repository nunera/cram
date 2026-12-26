// node --test: the black hole in the night sky (blackhole.ts): where it and Saturn land, its shadow and photon ring, the dense disk
// band and the lensed halo over the shadow, the side coming toward us brighter, the look's colours, the smooth swirl, and
// the haze its glow bleeds into, fading into the sky with no edge
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { GLOW, SWIRL, blackHoleExtent, blackHoleModel, blackHoleReach, hazeDensity, paintBlackHole, rimThin, skyPlaces } from './blackhole.ts';
import { firstDifference } from './frames.ts';
import { TURN, saturnExtent, saturnRadius } from './saturn.ts';
import type { LookColours, Rgb } from './sky.ts';

const DUSK: LookColours = {
	ground: [10, 12, 20],
	ink: [240, 240, 245],
	sweep: [
		[230, 90, 70],
		[235, 200, 110],
		[90, 170, 230]
	]
};
const PLUM: LookColours = {
	ground: [12, 10, 18],
	ink: [240, 238, 245],
	sweep: [
		[200, 60, 150],
		[170, 110, 220],
		[150, 220, 120]
	]
};

/** The opacity the disk's gas and the photon ring are drawn at, or more where the haze lies under them; the haze on its
 * own is fainter (`GLOW.alpha`). */
const SOLID = 200;
/** A frame's dots of the hole itself (the disk, the photon ring) that show something other than the ground (lit), and
 * how bright they are over it as they show. */
const lit = (d: Uint8ClampedArray, p: number, c: LookColours) => d[p + 3] >= SOLID && (d[p] !== c.ground[0] || d[p + 1] !== c.ground[1] || d[p + 2] !== c.ground[2]);
const shine = (d: Uint8ClampedArray, p: number, c: LookColours) => ((d[p] + d[p + 1] + d[p + 2] - c.ground[0] - c.ground[1] - c.ground[2]) * d[p + 3]) / 255;
/** A dot of the haze alone: fainter than the hole's own dots. */
const haze = (d: Uint8ClampedArray, p: number) => d[p + 3] > 0 && d[p + 3] < SOLID;

/** The share of the dots in a box (in shadow radii from the centre, y down) that are lit. */
function density(f: { w: number; h: number; cx: number; cy: number; d: Uint8ClampedArray }, Rs: number, x0: number, x1: number, y0: number, y1: number, c = DUSK) {
	let n = 0;
	let on = 0;
	for (let y = 0; y < f.h; y++)
		for (let x = 0; x < f.w; x++) {
			const dx = (x + 0.5 - f.cx) / Rs;
			const dy = (y + 0.5 - f.cy) / Rs;
			if (dx < x0 || dx >= x1 || dy < y0 || dy >= y1) continue;
			n++;
			if (lit(f.d, (y * f.w + x) * 4, c)) on++;
		}
	return { n, on, share: on / n };
}

/** The windows they must land well in: his, the common laptop and desktop ones, a phone and a narrow one. */
const WINDOWS = [
	[1568, 958],
	[1400, 900],
	[1920, 1080],
	[390, 844],
	[1000, 800],
	[1280, 720],
	[2560, 1440],
	[844, 390]
] as const;
const SEEDS = Array.from({ length: 400 }, (_, i) => (i * 2654435761) >>> 0);

/** Where something with centre (`x`, `y`) and extent `e` reaches, as [left, top, right, bottom]. */
const reach = (p: { x: number; y: number }, e: { w: number; h: number }) => [p.x - e.w, p.y - e.h, p.x + e.w, p.y + e.h] as const;

test('the black hole is small with distance beside Saturn, and left out of a window too small for it', () => {
	for (const [W, H] of WINDOWS) {
		const { saturn, hole } = skyPlaces(W, H, 1);
		assert.equal(saturn.r, saturnRadius(W, H), `Saturn keeps its size at ${W}×${H}`);
		if (!hole) {
			assert.ok(Math.min(W, H) < 600, `only left out of a small window, not ${W}×${H}`);
			continue;
		}
		assert.ok(Math.min(W, H) >= 600, `left out of a small window ${W}×${H}`);
		const e = blackHoleExtent(hole.r);
		assert.ok(hole.r >= 0.18 * saturn.r && hole.r <= 0.25 * saturn.r, `its shadow ${(hole.r / saturn.r).toFixed(2)} of Saturn's planet at ${W}×${H}`);
		// the shadow small beside its wide disk
		assert.ok(e.w >= 3.8 * hole.r, `it reaches ${(e.w / hole.r).toFixed(1)} shadow radii across at ${W}×${H}`);
		const share = e.w / saturnExtent(saturn.r).w;
		assert.ok(share >= 0.3 && share <= 0.45, `${(share * 100).toFixed(0)}% of Saturn's width at ${W}×${H}`);
	}
});

test('wherever they land, they never clash, stay inside the window and clear of the course rail and the top bar', () => {
	for (const [W, H] of WINDOWS)
		for (const seed of SEEDS) {
			const { saturn, hole } = skyPlaces(W, H, seed);
			const at = `${W}×${H}, seed ${seed}`;
			// Saturn, and the black hole's disk: its haze fades to nothing, so it may run off the window or under the page
			const boxes = [reach(saturn, saturnExtent(saturn.r))];
			if (hole) boxes.push(reach(hole, blackHoleExtent(hole.r)));
			for (const [l, t, r, b] of boxes) {
				assert.ok(r <= W - 16 && b <= H - 16, `inside the window with a margin at ${at}`);
				// the folded course rail down the left (about 98 px) and the top bar or Home's header (up to about 66 px)
				assert.ok(l >= 98 + 16, `clear of the course rail at ${at}: from ${l.toFixed(0)} px`);
				assert.ok(t >= 72, `clear of the top bar at ${at}: from ${t.toFixed(0)} px`);
			}
			if (Math.min(W, H) >= 600) assert.ok(hole, `the black hole always finds a spot at ${at}`);
			if (!hole) continue;
			// but none of it, haze and all, comes near Saturn
			const [a] = boxes;
			const b = reach(hole, blackHoleReach(hole.r));
			const apart = Math.max(b[0] - a[2], a[0] - b[2], b[1] - a[3], a[1] - b[3]);
			assert.ok(apart >= 40, `a clear gap between Saturn and the black hole's haze at ${at}: ${apart.toFixed(0)} px`);
		}
});

test('its haze doesn’t push the black hole in toward the page, behind the text: its disk lands right up to the rail and the window’s edges', () => {
	for (const [W, H] of [
		[1568, 958],
		[1920, 1080]
	] as const) {
		// the closest its disk comes to the rail, the top bar, and the right and bottom edges, over many page loads
		const near = [Infinity, Infinity, Infinity, Infinity];
		for (const seed of SEEDS) {
			const { hole } = skyPlaces(W, H, seed);
			const [l, t, r, b] = reach(hole!, blackHoleExtent(hole!.r));
			[l - (98 + 16), t - 72, W - 16 - r, H - 16 - b].forEach((v, k) => (near[k] = Math.min(near[k], v)));
		}
		assert.ok(Math.max(...near) < 8, `at ${W}×${H} its disk comes within ${near.map((v) => v.toFixed(0)).join(', ')} px of the rail, the top bar, the right and the bottom`);
	}
});

test('they land in the sides of the sky, not behind the middle column where pages keep their text', () => {
	for (const [W, H] of WINDOWS) {
		const sides = { saturn: new Set<string>(), hole: new Set<string>() };
		for (const seed of SEEDS) {
			const { saturn, hole } = skyPlaces(W, H, seed);
			for (const [name, p] of [['saturn', saturn], ['hole', hole]] as const) {
				if (!p) continue;
				assert.ok(p.x <= 0.3 * W || p.x >= 0.7 * W, `${name} in the middle column at ${W}×${H}, seed ${seed}: ${(p.x / W).toFixed(2)} across`);
				sides[name].add(p.x < W / 2 ? 'left' : 'right');
				sides[name].add(p.y < H / 2 ? 'high' : 'low');
			}
		}
		// both sides, high and low, wherever there is room for them (a phone's left is the rail's)
		const want = W >= 1000 ? 4 : 2;
		assert.ok(sides.saturn.size >= want, `Saturn lands ${[...sides.saturn]} at ${W}×${H}`);
		if (Math.min(W, H) >= 600) assert.ok(sides.hole.size >= want, `the black hole lands ${[...sides.hole]} at ${W}×${H}`);
	}
});

test('each page load lands them somewhere new; the same load keeps them put', () => {
	const key = (s: number) => {
		const { saturn, hole } = skyPlaces(1568, 958, s);
		return `${Math.round(saturn.x)},${Math.round(saturn.y)} ${Math.round(hole!.x)},${Math.round(hole!.y)}`;
	};
	assert.deepEqual(skyPlaces(1568, 958, 7), skyPlaces(1568, 958, 7), 'the same seed, the same spots');
	const spots = new Set(SEEDS.slice(0, 50).map(key));
	assert.ok(spots.size >= 49, `50 loads gave ${spots.size} different pairs of spots`);
	// spread out rather than piled against an edge: Saturn's centre across 20 px cells of his window
	const cells = new Set(SEEDS.map((s) => {
		const { saturn } = skyPlaces(1568, 958, s);
		return `${Math.floor(saturn.x / 20)},${Math.floor(saturn.y / 20)}`;
	}));
	assert.ok(cells.size >= 0.8 * SEEDS.length, `Saturn's ${SEEDS.length} spots fall in ${cells.size} cells`);
});

test('a resize keeps each where it was relative to the window, still inside it', () => {
	let moved = 0;
	for (const seed of SEEDS)
		for (const [[W1, H1], [W2, H2]] of [
			[[1568, 958], [1500, 930]],
			[[1920, 1080], [1700, 1000]]
		] as const) {
			const a = skyPlaces(W1, H1, seed);
			const b = skyPlaces(W2, H2, seed);
			const near = (p: { x: number; y: number }, q: { x: number; y: number }) => Math.abs(p.x / W1 - q.x / W2) < 0.04 && Math.abs(p.y / H1 - q.y / H2) < 0.04;
			assert.ok(near(a.saturn, b.saturn), `Saturn stays put at seed ${seed}: ${W1}×${H1} → ${W2}×${H2}`);
			// the black hole only jumps when the smaller window would put it against Saturn
			if (!near(a.hole!, b.hole!)) moved++;
		}
	assert.ok(moved <= 0.03 * 2 * SEEDS.length, `the black hole jumped on ${moved} resizes of ${2 * SEEDS.length}`);
});

test('the frame holds all of it, the haze too, and the hole’s own dots are past the disk’s extent only as haze', () => {
	for (const Rs of [8, 14, 21]) {
		const f = paintBlackHole(Rs, DUSK, 0);
		const e = blackHoleExtent(Rs);
		const box = blackHoleReach(Rs);
		let solid = 0;
		for (let y = 0; y < f.h; y++)
			for (let x = 0; x < f.w; x++) {
				const a = f.d[(y * f.w + x) * 4 + 3];
				if (a === 0) continue;
				const dx = Math.abs(x + 0.5 - f.cx);
				const dy = Math.abs(y + 0.5 - f.cy);
				assert.ok(dx <= box.w + 0.5 && dy <= box.h + 0.5, `Rs ${Rs}: a dot at (${x}, ${y}) past the hole's box`);
				if (a < SOLID) continue;
				solid++;
				assert.ok(dx <= e.w + 0.5 && dy <= e.h + 0.5, `Rs ${Rs}: a solid dot at (${x}, ${y}) past the disk's extent`);
			}
		assert.ok(solid > 0);
	}
});

test('the haze fades smoothly to nothing at its reach: no edge anywhere round it', () => {
	for (const Rs of [8, 11.6, 21]) {
		const box = blackHoleReach(Rs);
		const peak = hazeDensity(0, 0, Rs);
		assert.ok(peak > 0.2, `Rs ${Rs}: densest at the centre, ${peak}`);
		for (let k = 0; k < 72; k++) {
			const a = (k * Math.PI) / 36;
			let prev = peak;
			for (let d = 0.5; d < 1.5 * Math.max(box.w, box.h); d += 0.5) {
				const x = d * Math.cos(a);
				const y = d * Math.sin(a);
				const v = hazeDensity(x, y, Rs);
				assert.ok(v <= prev + 1e-12, `Rs ${Rs}: it thickens again ${d} out at ${k * 5}°`);
				assert.ok(prev - v < 0.01, `Rs ${Rs}: a step ${d} out at ${k * 5}°`);
				// where it ends it has already all but gone: no rim
				if (v === 0 && prev > 0) assert.ok(prev < 0.003 * peak, `Rs ${Rs}: it stops at ${prev.toFixed(4)} ${d} out at ${k * 5}°`);
				if (Math.abs(x) > box.w || Math.abs(y) > box.h) assert.equal(v, 0, `Rs ${Rs}: haze past the hole's box at ${k * 5}°`);
				prev = v;
			}
			assert.equal(prev, 0);
		}
	}
});

test('at the strong level he picked, the haze spreads well past the disk, wider across than up, like the disk', () => {
	const Rs = 11.6;
	const e = blackHoleExtent(Rs);
	const f = paintBlackHole(Rs, DUSK, 0);
	let across = 0;
	let up = 0;
	let n = 0;
	for (let y = 0; y < f.h; y++)
		for (let x = 0; x < f.w; x++) {
			if (!haze(f.d, (y * f.w + x) * 4)) continue;
			n++;
			across = Math.max(across, Math.abs(x + 0.5 - f.cx));
			up = Math.max(up, Math.abs(y + 0.5 - f.cy));
		}
	assert.ok(across > 2.2 * e.w, `it reaches ${(across / e.w).toFixed(1)} of the disk's extent across`);
	assert.ok(up > 2.5 * e.h, `it reaches ${(up / e.h).toFixed(1)} of the disk's extent up`);
	assert.ok(across > up, 'wider across than up');
	// the strong haze, not a medium one
	const medium = paintBlackHole(Rs, DUSK, 0, undefined, 1);
	let m = 0;
	for (let p = 0; p < medium.d.length; p += 4) if (haze(medium.d, p)) m++;
	assert.ok(GLOW.strength > 1 && n > 1.4 * m, `${n} haze dots at the strong level, ${m} at the medium`);
});

test('the disk thins at its rim to the sky’s own density, and only there', () => {
	const inner = 6;
	const outer = 19.5;
	const floor = 0.1;
	assert.equal(rimThin(inner, inner, outer, 0.65, floor), 1);
	assert.equal(rimThin(9, inner, outer, 0.65, floor), 1);
	assert.ok(Math.abs(rimThin(outer, inner, outer, 0.65, floor) - floor) < 1e-9);
	let prev = 1;
	for (let r = inner; r <= outer; r += 0.1) {
		const v = rimThin(r, inner, outer, 0.65, floor);
		assert.ok(v <= prev + 1e-12 && v >= floor - 1e-12, `at ${r.toFixed(1)} M`);
		prev = v;
	}
});

test('the shadow is an opaque black disc, hugged by a crisp, unbroken photon ring, the brightest thing in it', () => {
	for (const Rs of [14, 21]) {
		const f = paintBlackHole(Rs, DUSK, 0);
		let inside = 0;
		let dark = 0;
		for (let y = 0; y < f.h; y++)
			for (let x = 0; x < f.w; x++) {
				const dx = x + 0.5 - f.cx;
				const dy = y + 0.5 - f.cy;
				const p = (y * f.w + x) * 4;
				if (Math.hypot(dx, dy) >= 0.9 * Rs) continue;
				// no star shows through any of it
				assert.equal(f.d[p + 3], 255, `Rs ${Rs}: a see-through dot in the shadow at (${x}, ${y})`);
				// above the band crossing in front of it, it is the ground
				if (dy < -0.1 * Rs) {
					inside++;
					if (!lit(f.d, p, DUSK)) dark++;
				}
			}
		assert.ok(dark === inside, `Rs ${Rs}: ${inside - dark} lit dots in the shadow`);
		// all round its top half a bright dot just outside the shadow nearly every step of the way: the ring is a soft
		// dither through the air, not a drawn line, but never a long gap
		let ringShine = 0;
		let on = 0;
		let gap = 0;
		let longest = 0;
		for (let k = 0; k <= 180; k++) {
			const a = (k * Math.PI) / 180;
			const x = Math.floor(f.cx + (Rs + 0.6) * Math.cos(a));
			const y = Math.floor(f.cy - (Rs + 0.6) * Math.sin(a));
			const p = (y * f.w + x) * 4;
			if (lit(f.d, p, DUSK)) {
				on++;
				gap = 0;
				ringShine += shine(f.d, p, DUSK);
			} else longest = Math.max(longest, ++gap);
		}
		assert.ok(on >= 0.75 * 181, `Rs ${Rs}: the ring ${on} of 181 steps lit`);
		assert.ok(longest * (Math.PI / 180) * Rs < 2.5, `Rs ${Rs}: a gap ${longest}° long`);
		let diskShine = 0;
		let disk = 0;
		for (let p = 0; p < f.d.length; p += 4)
			if (lit(f.d, p, DUSK)) {
				diskShine += shine(f.d, p, DUSK);
				disk++;
			}
		assert.ok(ringShine / on > 1.3 * (diskShine / disk), `Rs ${Rs}: the ring ${(ringShine / on).toFixed(0)} against ${(diskShine / disk).toFixed(0)} on average`);
	}
});

test('a dense band crosses in front of the shadow and reaches well past it both ways', () => {
	const Rs = 21;
	const f = paintBlackHole(Rs, DUSK, 0);
	// across the shadow's lower half, in front of it
	let best = 0;
	for (let y = 0.05; y < 0.6; y += 1 / Rs) best = Math.max(best, density(f, Rs, -0.8, 0.8, y, y + 1 / Rs).share);
	assert.ok(best > 0.85, `its densest row across the shadow ${(best * 100).toFixed(0)}% lit`);
	assert.ok(density(f, Rs, -0.8, 0.8, 0.1, 0.5).share > 0.5, 'the band is solid across the shadow');
	// out past the shadow on both sides, along the disk's line
	for (const [x0, x1, side] of [
		[-3, -1.6, 'left'],
		[1.6, 3, 'right']
	] as const)
		assert.ok(density(f, Rs, x0, x1, -0.4, 0.4).share > 0.3, `the band reaches out to the ${side}`);
});

test('the lensed far side arches unbroken over the shadow, with a thinner arc under it', () => {
	const Rs = 21;
	const f = paintBlackHole(Rs, DUSK, 0);
	// every way out from the centre across the top meets the halo, outside the photon ring, if sparsely through the
	// air on the side going away (the disk dithers thinner since it sank into the sky's haze)
	for (let k = 20; k <= 160; k++) {
		const a = (k * Math.PI) / 180;
		let on = 0;
		let n = 0;
		for (let t = 1.15 * Rs; t < 2 * Rs; t += 0.5, n++) if (lit(f.d, (Math.floor(f.cy - t * Math.sin(a)) * f.w + Math.floor(f.cx + t * Math.cos(a))) * 4, DUSK)) on++;
		assert.ok(on >= 0.18 * n, `the halo broken at ${k}°: ${on} of ${n}`);
	}
	const over = density(f, Rs, -1.2, 1.2, -2.1, -1.1);
	const under = density(f, Rs, -1.2, 1.2, 1.1, 2.1);
	assert.ok(over.share > 0.4, `the halo ${(over.share * 100).toFixed(0)}% lit`);
	assert.ok(under.on > 0.25 * over.on, `an arc under the shadow: ${under.on} dots`);
	assert.ok(under.on < 0.8 * over.on, `the arc under it (${under.on}) thinner than the halo (${over.on})`);
});

test('the side of the disk coming toward us is brighter than the side going away, which still shows', () => {
	const Rs = 21;
	const f = paintBlackHole(Rs, DUSK, 0);
	let left = 0;
	let right = 0;
	for (let y = 0; y < f.h; y++)
		for (let x = 0; x < f.w; x++) {
			const dx = x + 0.5 - f.cx;
			const p = (y * f.w + x) * 4;
			if (Math.abs(dx) < 1.2 * Rs || !lit(f.d, p, DUSK)) continue;
			if (dx < 0) left += shine(f.d, p, DUSK);
			else right += shine(f.d, p, DUSK);
		}
	assert.ok(left > 1.6 * right, `coming toward us ${left}, going away ${right}`);
	assert.ok(right > 0.2 * left, `going away it still shows: ${right} against ${left}`);
});

/** Which of the ink and the sweep's colours each lit dot in a frame is nearest, by its hue (its colour over its
 * brightness), on the left and right of the shadow. */
function hues(c: LookColours) {
	const f = paintBlackHole(21, c, 0);
	const hue = (r: number, g: number, b: number): Rgb => {
		const s = r + g + b || 1;
		return [r / s, g / s, b / s];
	};
	const refs = [c.ink, ...c.sweep].map((s) => hue(...s));
	const left = [0, 0, 0, 0];
	const right = [0, 0, 0, 0];
	for (let y = 0; y < f.h; y++)
		for (let x = 0; x < f.w; x++) {
			const p = (y * f.w + x) * 4;
			if (!lit(f.d, p, c)) continue;
			const h = hue(f.d[p] - c.ground[0], f.d[p + 1] - c.ground[1], f.d[p + 2] - c.ground[2]);
			const dist = refs.map((s) => Math.hypot(s[0] - h[0], s[1] - h[1], s[2] - h[2]));
			(x + 0.5 < f.cx ? left : right)[dist.indexOf(Math.min(...dist))]++;
		}
	return { f, left, right };
}

test('it is painted by heat in the look: white-hot ink, then a1 and a2, and a3 only at the faint rim', () => {
	for (const [name, c] of [
		['dusk', DUSK],
		['plum', PLUM]
	] as const) {
		const { left, right } = hues(c);
		const all = left.map((v, i) => v + right[i]);
		const sum = all.reduce((a, b) => a + b);
		assert.ok(left[0] > 40, `${name}: ${left[0]} white-hot dots coming toward us`);
		assert.ok(all[1] > 0.15 * sum && all[2] > 0.15 * sum, `${name}: a1 ${all[1]}, a2 ${all[2]} of ${sum}`);
		// going away the gas is dimmer, not another colour
		const r = right.reduce((a, b) => a + b);
		assert.ok(right[3] < 0.1 * r, `${name}: ${right[3]} of ${r} dots going away in a3`);
	}
	// another look, other colours
	const a = paintBlackHole(21, DUSK, 0).d;
	const b = paintBlackHole(21, PLUM, 0).d;
	let same = 0;
	for (let p = 0; p < a.length; p += 4) if (a[p + 3] && a[p] === b[p] && a[p + 2] === b[p + 2]) same++;
	assert.ok(same < 0.2 * (a.length / 4), `${same} dots the same in another look`);
});

/** The share of the hole's own dots (any dot of the disk, ring or shadow either frame shows; the haze has its own test)
 * that visibly differ between two frames: on or off, or a shade more than a few steps apart (a colour drifting a step
 * at a time reads as smooth). */
const change = (a: Uint8ClampedArray, b: Uint8ClampedArray) => {
	let n = 0;
	let on = 0;
	for (let p = 0; p < a.length; p += 4) {
		if (a[p + 3] < SOLID && b[p + 3] < SOLID) continue;
		on++;
		if (a[p + 3] !== b[p + 3] || Math.abs(a[p] - b[p]) + Math.abs(a[p + 1] - b[p + 1]) + Math.abs(a[p + 2] - b[p + 2]) > 24) n++;
	}
	return n / on;
};

test('the disk swirls smoothly: each painted frame changes only a few of its dots, steadily, never a burst', () => {
	for (const Rs of [14, 21]) {
		const m = blackHoleModel(Rs, DUSK);
		const steps: number[] = [];
		let prev = new Uint8ClampedArray(m.w * m.h * 4);
		m.paint(0, prev);
		for (let f = 1; f <= 80; f++) {
			const next = new Uint8ClampedArray(m.w * m.h * 4);
			m.paint((f * 1000) / TURN.fps, next);
			steps.push(change(prev, next));
			prev = next;
		}
		const mean = steps.reduce((s, v) => s + v, 0) / steps.length;
		const max = Math.max(...steps);
		assert.ok(max < 0.02, `Rs ${Rs}: at most ${(max * 100).toFixed(2)}% of the dots change in a frame`);
		assert.ok(max < 3 * mean, `Rs ${Rs}: no burst, ${(max * 100).toFixed(2)}% against ${(mean * 100).toFixed(2)}% on average`);
		assert.ok(steps.filter((s) => s > 0).length >= 0.95 * steps.length, `Rs ${Rs}: it moves on nearly every frame`);
	}
	assert.ok(SWIRL.dotsPerSecond >= 3 && SWIRL.dotsPerSecond < TURN.ringDotsPerSecond, 'slow, slower than Saturn’s rings, as a far thing seems');
});

test('the haze turns slowly with the disk: a frame changes only a sliver of it, and over a minute it has moved', () => {
	const Rs = 11.6;
	const m = blackHoleModel(Rs, DUSK);
	const e = blackHoleExtent(Rs);
	// the haze on its own, out past the disk
	const outside = (x: number, y: number) => Math.abs(x + 0.5 - m.cx) > e.w || Math.abs(y + 0.5 - m.cy) > e.h;
	const frame = (ms: number) => {
		const d = new Uint8ClampedArray(m.w * m.h * 4);
		m.paint(ms, d);
		return d;
	};
	const hazeChange = (a: Uint8ClampedArray, b: Uint8ClampedArray) => {
		let n = 0;
		let on = 0;
		for (let y = 0; y < m.h; y++)
			for (let x = 0; x < m.w; x++) {
				const p = (y * m.w + x) * 4;
				if (!outside(x, y) || (!a[p + 3] && !b[p + 3])) continue;
				on++;
				if (a[p + 3] !== b[p + 3]) n++;
			}
		return n / on;
	};
	let prev = frame(0);
	let worst = 0;
	for (let f = 1; f <= 40; f++) {
		const next = frame((f * 1000) / TURN.fps);
		worst = Math.max(worst, hazeChange(prev, next));
		prev = next;
	}
	assert.ok(worst < 0.005, `at most ${(worst * 100).toFixed(2)}% of the haze changes in a frame`);
	const later = hazeChange(frame(0), frame(60_000));
	assert.ok(later > 0.02, `a minute on, ${(later * 100).toFixed(1)}% of the haze has moved`);
});

test('over a few seconds the disk has clearly swirled, and the time it is shown at is all that matters', () => {
	const a = paintBlackHole(14, DUSK, 0);
	assert.equal(firstDifference(paintBlackHole(14, DUSK, 0).d, a.d), -1, 'the same time paints the same frame');
	assert.ok(change(a.d, paintBlackHole(14, DUSK, 4000).d) > 0.1, 'four seconds on, plenty has moved');
	// a model painted at another time first paints the same frame
	const m = blackHoleModel(14, DUSK);
	const d = new Uint8ClampedArray(m.w * m.h * 4);
	m.paint(7300, d);
	m.paint(0, d);
	assert.equal(firstDifference(d, a.d), -1, 'a model painted at another time first paints the same frame');
});

test('painted frame after frame into the same dots, as the worker does, each frame is what it would be painted afresh', () => {
	for (const Rs of [11.6, 21]) {
		const m = blackHoleModel(Rs, DUSK);
		const fresh = blackHoleModel(Rs, DUSK);
		const afresh = (ms: number) => {
			const d = new Uint8ClampedArray(m.w * m.h * 4);
			fresh.paint(ms, d);
			return d;
		};
		const out = new Uint8ClampedArray(m.w * m.h * 4);
		// three seconds of frames, a moment, nearly and then all of the haze's round, back in time, a long while on (a
		// hidden tab), and once another buffer painted in between
		const steady = Array.from({ length: 60 }, (_, f) => (f * 1000) / TURN.fps);
		const times = [...steady, 2951, 3449.9, 3949.9, 3960, 3200, 63_200, 63_250, 63_300];
		times.forEach((ms, k) => {
			if (k === 30) m.paint(1234, new Uint8ClampedArray(m.w * m.h * 4));
			m.paint(ms, out);
			assert.equal(firstDifference(out, afresh(ms)), -1, `Rs ${Rs} at ${ms} ms`);
		});
	}
});
