/**
 * A black hole in the night sky (Sky.svelte), drawn like Saturn (saturn.ts) and kept pure so it can be tested: where
 * it and Saturn land, what a sight line through each dot meets as the hole bends it, and how its disk looks at any
 * moment of its turn, all in the sky's dither and the look's colours. blackhole.worker.ts paints it off the main thread.
 *
 * The model, in the hole's own units (its mass, M = 1): a Schwarzschild hole whose sight lines are traced as light
 * bends round it. A ray that passes within `B_C` (3√3) of the centre falls in, so the hole shows as a black disc that
 * size, its shadow; rays that only just miss it wind round before they leave, a crisp photon ring hugging the shadow,
 * the brightest thing in it. A thin accretion disk from `DISK.inner` (the innermost stable orbit, 6) to `DISK.outer`
 * lies nearly edge-on, open toward us by `DISK.tilt`. Its near half crosses in front of the shadow's lower part as a
 * wide band reaching well past it on both sides; its far half, behind the hole, is bent up over the shadow into a thick
 * halo that meets the band at both ends, and by the rays that pass under the hole into a thinner arc beneath it: the
 * look of Gargantua in the film Interstellar.
 *
 * Each ray is traced once per model: the orbit equation of light, u'' + u = 3u² (u the inverse radius), along the
 * plane the ray turns in, from the viewer in, through its first three crossings of the disk's plane or until it falls
 * in or leaves. The first crossing that lands on the disk is what the dot shows. The gas there is on a circular orbit:
 * hottest and brightest at the disk's inner edge, cooling and dimming gently outward through brighter and darker
 * ringlets; the side coming toward us (the left) brighter and whiter than the side going away (Doppler beaming), all of
 * it dimmed a little climbing out of the hole's pull. Its colour runs by heat through the look: the ink at the white-hot
 * inner edge, then a1, then a2, the last of the sweep (a3) only tinting the faint outer rim.
 *
 * The disk turns (`SWIRL`), its inner orbits faster, as Kepler has it. As on Saturn's rings, each orbit is cut into
 * cells about a dot long carrying its streaks and hot clumps, repeating `SPIN` times round, and a dot shows the blend of
 * the two cells it lies between; the dither holds still on screen, so as the streaks swirl by a few dots change at a
 * time, steadily, and nothing blinks.
 *
 * It is meant to read as farther off than Saturn and part of the sky rather than drawn on top of it (`AIR`): smaller,
 * its colours sunk toward the sky's ground, its dither sparser, its dots a little see-through, its photon ring a soft
 * dither rather than a stark white line, its disk thinning at its rim to the sky's own density (`rimThin`), its swirl
 * slow, and the nearer stars drift in front of it (Sky.svelte lays its canvas under theirs). Its glow bleeds into a
 * haze (`GLOW`): faint see-through dots in the Milky Way's own dither and the disk's colours, cooling outward, densest
 * round the hole and fading smoothly to nothing (`hazeDensity`), its wisps turning slowly with the disk. Zachary picked
 * it, strong: "i watn teh glow to be kinda from teh background not look like its on top".
 */
import { grain, noise, saturnExtent, saturnRadius } from './saturn.ts';
import { SKY_SEED, type LookColours, type Rgb } from './sky.ts';

/** The radius of the shadow, in M: rays closer to the centre than this fall in. */
const B_C = 3 * Math.sqrt(3);

const DISK = {
	/** how far it opens toward us, in radians */
	tilt: 0.18,
	/** how far its long axis turns up to the right, in radians */
	roll: 0.05,
	/** its inner and outer edges, in M: wide, so the shadow is small beside the disk */
	inner: 6,
	outer: 19.5
};

/** How fast the disk turns: its inner edge moves `dotsPerSecond`, the rest slower as the orbits widen; slow, as a far
 * thing seems. */
export const SWIRL = { dotsPerSecond: 4.5 } as const;

/** The air between: the share of each colour sunk toward the ground, how much of the disk's light (the dither's
 * density) still gets through, how opaque its lit dots are, the share of the outer disk that thins to `SKY_DENSITY`,
 * and the photon ring's dither density. */
const AIR = { fade: 0.3, light: 0.62, alpha: 0.85, rim: 0.65, ring: 0.85 } as const;

/** The dither density of the Milky Way's dust round the hole, which the disk's rim thins to. */
const SKY_DENSITY = 0.12;

/**
 * The haze the glow bleeds into: its density at the centre (`peak`); an ellipse turned with the disk, `across` and `up`
 * times the disk's extent to where it has thinned to 1/e; fading out from `fade` of those to nothing at `reach`; how
 * strongly it is drawn (`strength`: he picked the strong one, 1.8 times the medium); and its wisps, `wisps` round,
 * turning once every `turn` ms, each dot of it looked at again every `every` ms.
 */
export const GLOW = { peak: 0.3, across: 1.5, up: 2.1, fade: 1.5, reach: 2.2, strength: 1.8, wisps: 14, turn: 240_000, every: 500 } as const;

/** Where Saturn and the black hole may land, in CSS px: `margin` inside the window's edges, below `top` (the top bar,
 * or Home's header) and right of `rail` (the folded course rail down the left of a course's pages), with `gap` between
 * the two, and their centres in the outer `side` of the window's width on either side: the middle column is where
 * pages keep their text. */
const LAND = { margin: 16, top: 72, rail: 98, gap: 40, side: 0.3 } as const;
/** The runs the haze's dots are kept in by their moment in `GLOW.every`, so a frame looks only at the dots whose moment
 * came round since the last one. */
const BUCKETS = 64;
/** Room for rounding where a dot is sorted as never changing: one that close is looked at every time instead. */
const SURE = 1e-9;

/** How many spots the black hole tries before it gives up on a window too cramped to keep it clear of Saturn. */
const TRIES = 64;

/** Each orbit's streaks repeat every 1/SPIN of the way round. */
const SPIN = 6;

/** How far it reaches from its centre across (`w`) and up (`h`), in shadow radii, traced once and rounded up a little
 * (blackhole.test.ts checks every painted dot lies inside). */
const REACH = { w: 4, h: 2.3 };

const sT = Math.sin(DISK.tilt);
const cT = Math.cos(DISK.tilt);
const sR = Math.sin(DISK.roll);
const cR = Math.cos(DISK.roll);

const clamp01 = (v: number) => (v < 0 ? 0 : v > 1 ? 1 : v);
const smooth = (a: number, b: number, v: number) => {
	const t = clamp01((v - a) / (b - a));
	return t * t * (3 - 2 * t);
};
const mix = (a: Rgb, b: Rgb, t: number): Rgb => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];

/** The haze at (`dx`, `dy`) dots from the centre (y down) of a hole whose shadow is `Rs` across, as a dither density
 * (before `GLOW.strength`): densest at the centre, and thinning smoothly to exactly nothing at `GLOW.reach`, so it
 * has no edge. */
export function hazeDensity(dx: number, dy: number, Rs: number): number {
	const q = hazeRadius(dx, dy, Rs);
	if (q >= GLOW.reach) return 0;
	return GLOW.peak * Math.exp(-q * q) * (1 - smooth(GLOW.fade, GLOW.reach, q));
}

/** How far out (`dx`, `dy`) dots is in the haze's ellipse, 1 where it has thinned to 1/e. */
function hazeRadius(dx: number, dy: number, Rs: number): number {
	const u = dx * cR - dy * sR;
	const v = dx * sR + dy * cR;
	return Math.hypot(u / (GLOW.across * REACH.w * Rs), v / (GLOW.up * REACH.h * Rs));
}

/**
 * How much of the disk's light still shows at `r` M (between `inner` and `outer`): all of it but over the outer `rim`
 * share, where it thins smoothly to `floor`, so its edge dissolves into the sky's dither.
 */
export function rimThin(r: number, inner: number, outer: number, rim: number, floor: number): number {
	if (rim <= 0) return 1;
	return 1 - (1 - floor) * smooth(outer - rim * (outer - inner), outer, r);
}

/** Where a sight line crosses the disk: the radius, the angle round it, the light's shift `g` (above 1 bluer and
 * brighter, below 1 redder and dimmer) from the gas's motion and the hole's pull, and whether the ray had already
 * crossed the disk's plane once, wound round behind the hole. */
type DiskHit = { r: number; theta: number; g: number; behind: boolean };

/** What one sight line meets: whether it falls into the hole, and the first place it crosses the disk (null if it
 * misses it). */
type HoleHit = { falls: boolean; disk: DiskHit | null };

/** The orbit equation of light, u'' = 3u² − u, one fourth-order Runge-Kutta step of `h` from (u, u'). */
function step(u: number, w: number, h: number): [number, number] {
	const k1u = w;
	const k1w = 3 * u * u - u;
	let uu = u + (h / 2) * k1u;
	const k2u = w + (h / 2) * k1w;
	const k2w = 3 * uu * uu - uu;
	uu = u + (h / 2) * k2u;
	const k3u = w + (h / 2) * k2w;
	const k3w = 3 * uu * uu - uu;
	uu = u + h * k3u;
	const k4u = w + h * k3w;
	const k4w = 3 * uu * uu - uu;
	return [u + (h / 6) * (k1u + 2 * k2u + 2 * k3u + k4u), w + (h / 6) * (k1w + 2 * k2w + 2 * k3w + k4w)];
}

/** The step the rays are traced in, in radians round the hole. */
const H = 0.02;

/** What the sight line through (`X`, `Y`) meets, in M from the hole's centre on screen (y up). */
function blackHoleAt(X: number, Y: number): HoleHit {
	// in the disk's own tilt: a along its long axis, v across it on screen
	const a = X * cR + Y * sR;
	const v = -X * sR + Y * cR;
	const b = Math.hypot(a, v);
	if (b === 0) return { falls: true, disk: null };
	const ea = a / b;
	const ev = v / b;
	// the ray turns in the plane of the line of sight o and the screen direction e; at an angle psi round from o it is
	// at r (cos psi o + sin psi e), and crosses the disk where that is square to the disk's axis
	// n = (0, cos tilt, sin tilt), every half turn from psi0
	let psi0 = Math.atan2(-sT, ev * cT);
	if (psi0 <= 0) psi0 += Math.PI;
	let u = 0;
	let w = 1 / b;
	let psi = 0;
	let cross = psi0;
	let disk: DiskHit | null = null;
	let crossings = 0;
	while (psi < 4 * Math.PI) {
		while (!disk && crossings < 3 && cross <= psi + H) {
			const [cu, cw] = step(u, w, cross - psi);
			crossings++;
			if (cu > 0) {
				const r = 1 / cu;
				if (r >= DISK.inner && r <= DISK.outer) disk = { ...hitAt(r, cw, cross, ea, ev), behind: crossings > 1 };
			}
			cross += Math.PI;
		}
		[u, w] = step(u, w, H);
		psi += H;
		if (u > 0.5) return { falls: true, disk };
		if (u < 0) return { falls: false, disk };
	}
	return { falls: false, disk };
}

/** The disk where a ray crosses it at `r`, its u' `w`, `psi` round the hole in the plane of (`ea`, `ev`) on screen. */
function hitAt(r: number, w: number, psi: number, ea: number, ev: number): Omit<DiskHit, 'behind'> {
	const s = Math.sin(psi);
	const c = Math.cos(psi);
	// where: in screen axes (a, v, z toward the viewer), then on the disk, along its long axis and toward the viewer
	const pv = r * s * ev;
	const pz = r * c;
	const theta = Math.atan2(-pv * sT + pz * cT, r * s * ea);
	// the way the light leaves toward us, against the way the ray was traced: r' = -w r²
	const dr = -w * r * r;
	let ka = -(dr * s * ea + r * c * ea);
	let kv = -(dr * s * ev + r * c * ev);
	let kz = -(dr * c - r * s);
	const kl = Math.hypot(ka, kv, kz);
	ka /= kl;
	kv /= kl;
	kz /= kl;
	// the gas goes round so that its left side comes toward us: along sin(theta) d1 − cos(theta) d2
	const along = Math.sin(theta) * ka - Math.cos(theta) * (-kv * sT + kz * cT);
	// its speed as a still observer there sees it, and the shift of its light on its way to us
	const speed = Math.sqrt(1 / (r - 2));
	const g = (Math.sqrt(1 - 2 / r) * Math.sqrt(1 - speed * speed)) / (1 - speed * along);
	return { r, theta, g };
}

/** How far the black hole reaches from its centre, across (`w`) and up (`h`), for a shadow `r` across. */
export function blackHoleExtent(r: number): { w: number; h: number } {
	return { w: REACH.w * r, h: REACH.h * r };
}

/** How far the black hole reaches as drawn, its haze and all, across (`w`) and up (`h`) from its centre, for a shadow
 * `r` across: the box round the haze's ellipse where it ends. */
export function blackHoleReach(r: number): { w: number; h: number } {
	const a = GLOW.reach * GLOW.across * REACH.w * r;
	const b = GLOW.reach * GLOW.up * REACH.h * r;
	return { w: Math.hypot(a * cR, b * sR), h: Math.hypot(a * sR, b * cR) };
}

/** Where something reaching `e` from its centre lands in a `W` × `H` window for three draws in [0, 1): `side` picks
 * the strip down the left or the right of the sky (`LAND.side`), `across` and `down` how far along it its centre goes.
 * The draws are shares of the room it has, so the same draws land in the same place relative to the window at any
 * size, always inside it. A strip too narrow to hold it gives way to the other, and with neither (a tiny window) the
 * whole width will do. */
function landing(W: number, H: number, e: { w: number; h: number }, side: number, across: number, down: number) {
	const lo = LAND.rail + LAND.margin + e.w;
	const hi = W - LAND.margin - e.w;
	const strips = [
		[lo, Math.min(hi, LAND.side * W)],
		[Math.max(lo, (1 - LAND.side) * W), hi]
	].filter(([a, b]) => a <= b);
	const [a, b] = strips[side < 0.5 ? 0 : strips.length - 1] ?? [lo, Math.max(lo, hi)];
	const top = LAND.top + e.h;
	const bottom = Math.max(top, H - LAND.margin - e.h);
	return { x: a + across * (b - a), y: top + down * (bottom - top) };
}

/**
 * Where Saturn and the black hole sit in a `W` × `H` window for a page load's `seed`, in CSS px: each one's centre
 * (`x`, `y`) and radius `r` (Saturn's planet's, a little more than a twentieth of the window's short side; the black
 * hole's shadow's, so that it reaches 0.85 of that either side, small with distance). Another seed lands them somewhere
 * else; the same seed keeps them where they are as the window changes size (`landing`).
 *
 * Each lands anywhere in the strips down either side of the sky, high or low, inside the window, below the top bar and
 * clear of the course rail (`LAND`), so neither parks behind the middle column where the pages keep their text. Saturn
 * lands first; the black hole then lands by its disk, its haze free to fade off the window or under the page, and takes
 * the first of its spots that leaves a clear gap between Saturn and all of it, haze and all (`blackHoleReach`). In a
 * window too small or cramped for that it is left out, rather than crowding Saturn or the page.
 */
export function skyPlaces(W: number, H: number, seed: number): { saturn: { x: number; y: number; r: number }; hole: { x: number; y: number; r: number } | null } {
	const r = saturnRadius(W, H);
	const se = saturnExtent(r);
	const saturn = { ...landing(W, H, se, grain(0, 0, seed), grain(1, 0, seed), grain(2, 0, seed)), r };
	if (Math.min(W, H) < 600) return { saturn, hole: null };
	const Rs = (0.85 * r) / REACH.w;
	const disk = blackHoleExtent(Rs);
	const haze = blackHoleReach(Rs);
	for (let t = 1; t <= TRIES; t++) {
		const p = landing(W, H, disk, grain(3 * t, 0, seed), grain(3 * t + 1, 0, seed), grain(3 * t + 2, 0, seed));
		if (Math.abs(p.x - saturn.x) >= se.w + haze.w + LAND.gap || Math.abs(p.y - saturn.y) >= se.h + haze.h + LAND.gap) return { saturn, hole: { ...p, r: Rs } };
	}
	return { saturn, hole: null };
}

/** The black hole's frame as blackhole.worker.ts paints it: `w` × `h` dots, its centre at (`cx`, `cy`). */
export type BlackHoleFrame = { w: number; h: number; cx: number; cy: number };

/** The black hole worked out for a size and colours: its frame, and `paint`, which puts it as it is `ms` into its
 * turn into `out` (`w` × `h` dots, see-through where it isn't, left as it was there). Painting again a moment later into
 * the same `out`, it puts only the dots that can have changed, so nothing else may draw into that `out` in between. */
export type BlackHoleModel = BlackHoleFrame & { paint: (ms: number, out: Uint8ClampedArray) => void };

/**
 * The disk's light at `r` M from the centre before beaming, 0 to about 1.3: sharp at the inner edge and brightest just
 * outside it, dimming gently outward through brighter and darker ringlets and a narrow gap, fading at the outer edge.
 */
function diskGlow(r: number, seed: number): number {
	const edge = smooth(DISK.inner, DISK.inner + 0.35, r) * (1 + 0.35 * Math.exp(-(((r - 6.7) / 0.7) ** 2)));
	const fall = (DISK.inner / r) ** 0.55;
	const rim = 1 - smooth(DISK.outer - 3, DISK.outer, r);
	const ringlets = 1 + 0.5 * (0.6 * noise(r * 2.2, 0.5, 1 << 20, seed + 31) + 0.4 * noise(r * 5.5, 0.5, 1 << 20, seed + 32) - 0.5);
	const gap = 1 - 0.55 * Math.exp(-(((r - 12.6) / 0.4) ** 2));
	return edge * fall * rim * ringlets * gap;
}

/**
 * Everything about a black hole whose shadow is `Rs` dots across that holds still while its disk turns, worked out
 * once: the frame, what each dot sees, the disk's cells with their streaks and dither thresholds, and the haze round
 * it, drawn `haze` strong. `paint` puts it as it is `ms` into its turn into `out`, `w` × `h` dots.
 */
export function blackHoleModel(Rs: number, c: LookColours, seed = SKY_SEED, haze: number = GLOW.strength): BlackHoleModel {
	const e = blackHoleReach(Rs);
	const w = 2 * Math.ceil(e.w) + 4;
	const h = 2 * Math.ceil(e.h) + 4;
	const cx = w / 2;
	const cy = h / 2;
	// dots per M
	const s = Rs / B_C;
	const TAU = 2 * Math.PI;

	// the disk's orbits a dot apart, each cut into cells about a dot long, repeating `SPIN` times round
	const nRing = Math.max(1, Math.ceil((DISK.outer - DISK.inner) * s));
	const ring: { at: number; around: number; period: number; r: number; turn: number }[] = [];
	let cells = 0;
	// how far round the inner edge turns each ms, in radians, and each orbit as Kepler has it, slower further out
	const innerTurn = SWIRL.dotsPerSecond / (DISK.inner * s) / 1000;
	for (let i = 0; i < nRing; i++) {
		const r = DISK.inner + (i + 0.5) / s;
		const period = Math.max(1, Math.round((TAU * r * s) / SPIN));
		ring.push({ at: cells, around: period * SPIN, period, r, turn: innerTurn * (DISK.inner / r) ** 1.5 });
		cells += period;
	}
	// each cell's gas: streaks drawn out along the orbit, and hot clumps that whiten it
	const tex = new Float32Array(cells);
	for (const row of ring)
		for (let a = 0; a < row.period; a++) {
			const x = (a + 0.5) / row.period;
			const y = row.r * s;
			const streak = 0.6 * noise(x * 5, y * 0.45, 5, seed + 21) + 0.4 * noise(x * 13, y * 0.9, 13, seed + 22);
			const hot = smooth(0.62, 0.82, noise(x * 8, y * 0.3, 8, seed + 23));
			tex[row.at + a] = 0.8 + 0.55 * (streak - 0.5) + 0.35 * hot;
		}

	// colour by heat, through the look: the ink when white-hot, then a1, then a2, all seen through the haze
	const [a1, a2, a3] = c.sweep;
	const heatColour = (q: number): Rgb => (q > 0.85 ? mix(a1, c.ink, smooth(0.85, 1.15, q)) : mix(a2, a1, smooth(0.5, 0.85, q)));
	const far = (col: Rgb) => mix(col, c.ground, AIR.fade);
	const ink = far(c.ink);

	// what each dot sees, once
	const n = w * h;
	const kind = new Uint8Array(n); // 1 falls in (opaque), 2 disk, 4 photon ring
	const row = new Int32Array(n);
	const at = new Float64Array(n);
	const glow = new Float32Array(n);
	const colour = new Float32Array(n * 3);
	const along = (t: number, around: number) => {
		const f = t / TAU;
		return (f - Math.floor(f)) * around;
	};
	// the photon ring a dot and a half or so wide, just outside the shadow
	const ringWidth = Math.max(1.2, 0.07 * Rs);
	// only sight lines within the disk's extent meet anything; the haze round it needs no tracing
	const disk = blackHoleExtent(Rs);
	const x0 = Math.max(0, Math.floor(cx - disk.w) - 1);
	const x1 = Math.min(w, Math.ceil(cx + disk.w) + 1);
	const y0 = Math.max(0, Math.floor(cy - disk.h) - 1);
	const y1 = Math.min(h, Math.ceil(cy + disk.h) + 1);
	for (let y = y0; y < y1; y++)
		for (let x = x0; x < x1; x++) {
			const i = y * w + x;
			const X = (x + 0.5 - cx) / s;
			const Y = -(y + 0.5 - cy) / s;
			const hit = blackHoleAt(X, Y);
			if (hit.falls) kind[i] |= 1;
			let col: Rgb | null = null;
			const d = Math.hypot(X, Y) * s;
			if (!hit.falls && d < Rs + ringWidth && (!hit.disk || hit.disk.behind)) {
				// the photon ring, over the faint images of the disk wound round behind the hole there: brightest and
				// whitest on the side coming toward us, warmer going away, a soft white through the haze
				kind[i] |= 4;
				col = far(mix(a1, c.ink, 0.6 - 0.25 * Math.cos(Math.atan2(Y, X))));
			} else if (hit.disk) {
				const { r, theta, g } = hit.disk;
				const ri = Math.min(nRing - 1, Math.floor((r - DISK.inner) * s));
				kind[i] |= 2;
				row[i] = ri;
				at[i] = along(theta, ring[ri].around);
				// beamed as g^1.6, brighter coming toward us, dimmer going away but still there; thinning at the rim
				glow[i] = AIR.light * Math.min(1.8, 2 * diskGlow(r, seed) * g ** 1.6) * rimThin(r, DISK.inner, DISK.outer, AIR.rim, SKY_DENSITY / AIR.light);
				// whiter coming toward us, but the same hues going away; a3 only tints the faint outer rim
				col = far(mix(heatColour((DISK.inner / r) ** 0.7 * g ** 0.4), a3, 0.55 * smooth(DISK.outer - 4, DISK.outer, r)));
			}
			if (col) {
				colour[i * 3] = col[0];
				colour[i * 3 + 1] = col[1];
				colour[i * 3 + 2] = col[2];
			}
		}

	// The dither holds still on screen, one threshold per dot, and the disk turns beneath it, blended between its
	// cells: a dot changes only where the value under it crosses its threshold, or its shade drifts as a hot clump
	// passes. A dot shows where value^0.8 beats its threshold, a touch denser than the value: worked out once the other
	// way round.
	const thr = new Float32Array(n);
	for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) thr[y * w + x] = grain(x, y, seed + 24) ** (1 / 0.8);
	// The haze's dots, in their own still dither, each with its density, colour and place among the wisps. Its colour
	// is the disk's cooling outward: a1 near it, then a2, a3 in the far wisps, sunk a little toward the ground.
	const cool = (q: number): Rgb => mix(q < 0.6 ? mix(a1, a2, smooth(0.15, 0.6, q)) : mix(a2, a3, smooth(0.6, 1.4, q)), c.ground, 0.25);
	const hazeAt = new Int32Array(n).fill(-1);
	const hz: { dens: number; turn: number; rho: number; thr: number }[] = [];
	const hzColour: number[] = [];
	const hzDot: number[] = [];
	for (let y = 0; y < h; y++)
		for (let x = 0; x < w; x++) {
			const dx = x + 0.5 - cx;
			const dy = y + 0.5 - cy;
			const dens = haze * hazeDensity(dx, dy, Rs);
			if (dens <= 0) continue;
			hazeAt[y * w + x] = hz.length;
			hzDot.push(y * w + x);
			hz.push({ dens, turn: Math.atan2(dy, dx) / TAU, rho: Math.hypot(dx / disk.w, dy / disk.h), thr: grain(x, y, seed + 40) });
			hzColour.push(...cool(hazeRadius(dx, dy, Rs)));
		}
	// the haze's dots fainter the fainter it is drawn, never as solid as the disk's
	const hzAlpha = Math.min(0.6, 0.36 * Math.sqrt(haze));
	// The wisps turn so slowly that a dot of haze is looked at again only every `GLOW.every` ms, each dot at its own
	// moment in that, so the few that change are spread over the frames and each frame works out a share of them: a dot
	// shows the haze as it was at the last of its moments, whatever was painted before.
	const due = new Float64Array(hz.length);
	for (let j = 0; j < hz.length; j++) due[j] = grain(j, 7, seed + 42) * GLOW.every;
	const seen = new Float64Array(hz.length).fill(NaN);
	const on = new Uint8Array(hz.length);
	// The wisps scale a dot's density by 0.4 to 1.6, `noise` staying within [0, 1]: a dot that shows even at the least
	// always shows, one that doesn't even at the most never does, and only the rest come and go, looked at again at
	// their moments, kept in runs by when in `GLOW.every` those come.
	const turns = new Uint8Array(hz.length);
	const turning: number[] = [];
	for (let j = 0; j < hz.length; j++) {
		const { dens, thr: t } = hz[j];
		if (dens * 0.4 * (1 - SURE) > t) on[j] = 1;
		else if (dens * 1.6 * (1 + SURE) > t) {
			turns[j] = 1;
			turning.push(j);
		}
	}
	// run `b` of them is byMoment[first[b]] up to byMoment[first[b + 1]]
	const byMoment = Int32Array.from(turning).sort((p, q) => due[p] - due[q]);
	const first = new Int32Array(BUCKETS + 1);
	for (let b = 1, q = 0; b <= BUCKETS; b++) {
		while (q < byMoment.length && due[byMoment[q]] < (b * GLOW.every) / BUCKETS) q++;
		first[b] = q;
	}
	// every dot anything is ever drawn on, and the gas that can ever light there, where the disk's turning shows
	const dots: number[] = [];
	for (let i = 0; i < n; i++) if (kind[i] || hazeAt[i] >= 0) dots.push(i);
	let texMax = 0;
	for (const v of tex) if (v > texMax) texMax = v;
	const live = dots.filter((i) => kind[i] & 2 && glow[i] * texMax * (1 + SURE) > thr[i]);
	const shift = new Float64Array(nRing);
	const top: number[] = [0, 0, 0];
	const under: number[] = [0, 0, 0];

	/** Brings dot `j` of the haze to how it is at `ms`, as it was at the last of its moments: whether it changed. */
	const wisp = (j: number, ms: number) => {
		const when = Math.floor((ms - due[j]) / GLOW.every) * GLOW.every + due[j];
		if (seen[j] === when) return false;
		seen[j] = when;
		const p = hz[j];
		const was = on[j];
		on[j] = p.dens * (0.4 + 1.2 * noise(p.turn * GLOW.wisps + (when / GLOW.turn) * GLOW.wisps, p.rho * 2.2, GLOW.wisps, seed + 41)) > p.thr ? 1 : 0;
		return on[j] !== was;
	};
	/** Puts dot `i` as it is at `ms` into `out`, the rings' `shift` worked out for `ms`. */
	const put = (i: number, ms: number, out: Uint8ClampedArray) => {
		const o = i * 4;
		const k = kind[i];
		// what lies under the hole's own dot: the shadow, which hides everything behind it, or a dot of the haze if one
		// shows here now
		let ha = 0;
		const j = hazeAt[i];
		if (k & 1) {
			ha = 1;
			under[0] = c.ground[0];
			under[1] = c.ground[1];
			under[2] = c.ground[2];
		} else if (j >= 0) {
			if (turns[j]) wisp(j, ms);
			if (on[j]) {
				ha = hzAlpha;
				under[0] = hzColour[j * 3];
				under[1] = hzColour[j * 3 + 1];
				under[2] = hzColour[j * 3 + 2];
			}
		}
		// the hole's own dot: the ring and the gas, which let a little of what is under them through
		let ta = 0;
		if (k & 4) {
			if (AIR.ring > thr[i]) {
				ta = AIR.alpha;
				top[0] = colour[i * 3];
				top[1] = colour[i * 3 + 1];
				top[2] = colour[i * 3 + 2];
			}
		} else if (k & 2) {
			const rr = ring[row[i]];
			const p = at[i] + shift[row[i]];
			const a = Math.floor(p);
			const t = p - a;
			const val = glow[i] * (tex[rr.at + (a % rr.period)] * (1 - t) + tex[rr.at + ((a + 1) % rr.period)] * t);
			if (val > thr[i]) {
				// fainter gas a dimmer shade, the hottest clumps whiter, both gently with the distance
				const kk = 0.6 + 0.4 * Math.min(1, val);
				const white = 0.5 * clamp01(val - 0.8);
				for (let ch = 0; ch < 3; ch++) {
					const v = colour[i * 3 + ch] + (ink[ch] - colour[i * 3 + ch]) * white;
					top[ch] = c.ground[ch] + (v - c.ground[ch]) * kk;
				}
				ta = AIR.alpha;
			}
		}
		const a = ta + ha * (1 - ta);
		if (!a) {
			// nothing here now: see-through, the same whatever was painted before
			out[o] = c.ground[0];
			out[o + 1] = c.ground[1];
			out[o + 2] = c.ground[2];
			out[o + 3] = 0;
			return;
		}
		for (let ch = 0; ch < 3; ch++) out[o + ch] = (top[ch] * ta + under[ch] * ha * (1 - ta)) / a;
		out[o + 3] = a * 255;
	};

	// Painting a moment later (less than `GLOW.every`) into the `out` it painted last, it puts only the dots that can
	// have changed: the gas that can light, and the haze's dots whose moment came round since. Anything else (another
	// `out`, time gone back, or a longer wait, as while the tab was hidden) puts every dot.
	let last: Uint8ClampedArray | null = null;
	let lastMs = 0;
	const paint = (ms: number, out: Uint8ClampedArray) => {
		for (let r = 0; r < nRing; r++) shift[r] = (ms * ring[r].turn * ring[r].around) / TAU;
		const step = ms - lastMs;
		if (out !== last || !(step >= 0 && step < GLOW.every)) for (const i of dots) put(i, ms, out);
		else {
			// the runs from the last frame's moment in `GLOW.every` round to this one's, with one to spare either side
			const from = ((((lastMs % GLOW.every) + GLOW.every) % GLOW.every) / GLOW.every) * BUCKETS;
			const b0 = Math.floor(from) - 1;
			const runs = Math.min(BUCKETS, Math.floor(from + (step / GLOW.every) * BUCKETS) - b0 + 2);
			for (let k = 0; k < runs; k++) {
				const b = (b0 + k + BUCKETS) % BUCKETS;
				for (let q = first[b]; q < first[b + 1]; q++) if (wisp(byMoment[q], ms)) put(hzDot[byMoment[q]], ms, out);
			}
			for (const i of live) put(i, ms, out);
		}
		last = out;
		lastMs = ms;
	};
	return { w, h, cx, cy, paint };
}

/** The black hole `ms` into its turn for a shadow `Rs` dots across, on its own: see-through but for the hole; its
 * haze drawn `haze` strong. */
export function paintBlackHole(Rs: number, c: LookColours, ms: number, seed = SKY_SEED, haze: number = GLOW.strength): BlackHoleFrame & { d: Uint8ClampedArray<ArrayBuffer> } {
	const m = blackHoleModel(Rs, c, seed, haze);
	const d = new Uint8ClampedArray(m.w * m.h * 4);
	m.paint(ms, d);
	return { w: m.w, h: m.h, cx: m.cx, cy: m.cy, d };
}

/** What blackhole.worker.ts paints: a shadow `Rs` dots across in the colours `c`, held `still` or turning, at
 * `TURN.fps` like Saturn. `place` (its centre in CSS px, and the dots it was painted for) comes back with the frame. */
export type BlackHoleJob = { Rs: number; c: LookColours; still: boolean; place: { x: number; y: number; k: number; ratio: number } };
