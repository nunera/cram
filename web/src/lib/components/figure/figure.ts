/**
 * A ```figure block from JSON to things to draw. `load` reads and checks the spec (the same rules the server checks
 * tool calls with, crates/cram-core/src/figure.rs, so a figure that passed there draws here) and compiles every
 * expression; `fit` picks the window once, at the sliders' starting values; `draw` turns the figure into pixel
 * primitives for the current slider values, cheap enough to run on every slider frame.
 */

import type { Figure, FigureColor, FigureEnds, FigureExpr, FigureSlider } from '#lib/api/bindings.ts';
import { parse, ExprError, FUNCTIONS, CONSTANTS, type Compiled } from './expr.ts';
import { pathOf, px, py, regionPath, sampleFunction, sampleParametric, type View } from './sample.ts';
import type { Cand } from './place.ts';

/** A value of the sliders: an expression's variables after `x` / `t`. */
type Num = (s: ArrayLike<number>) => number;
/** A curve: x (or t) then the sliders. */
type Curve = (x: number, s: ArrayLike<number>) => number;
type P = [Num, Num];

export type Shape =
	| { type: 'function'; f: Curve; domain: [Num, Num] | null; dots: { x: Num; open: boolean }[] }
	| { type: 'parametric'; x: Curve; y: Curve; t: [Num, Num] }
	| { type: 'point'; at: P; open: boolean }
	| { type: 'vline'; x: Num }
	| { type: 'hline'; y: Num }
	| { type: 'vector'; to: P; from: P | null }
	| { type: 'segment'; from: P; to: P }
	| { type: 'line'; through: [P, P] }
	| { type: 'polygon'; points: P[] }
	| { type: 'circle'; center: P; r: Num }
	| { type: 'area'; top: Curve; bottom: Curve | null; from: Num; to: Num }
	| { type: 'tangent'; f: Curve; at: Num }
	| { type: 'secant'; f: Curve; at: [Num, Num] }
	| { type: 'text'; at: P; text: string }
	| { type: 'angle'; at: P; from: P; to: P };

/** `alt`: the item in words, for the figure's accessible description. */
export type Item = { shape: Shape; label: string; color: FigureColor; dashed: boolean; alt: string };
export type Mark = { at: Num; open: boolean; label: string; color: FigureColor };
export type Interval = { from: Num | null; to: Num | null; ends: FigureEnds; label: string; color: FigureColor };
export type Slider = { name: string; label: string; min: number; max: number; step: number; value: number };

export type Model = {
	kind: 'plot' | 'numberline';
	title: string;
	caption: string;
	x: [Num, Num] | null;
	y: [Num, Num] | null;
	grid: boolean;
	axes: boolean;
	aspect: number | null;
	items: Item[];
	points: Mark[];
	intervals: Interval[];
	sliders: Slider[];
	/** has vectors, circles, polygons or angles: drawn with equal scales */
	geometry: boolean;
};

/** in turn for items without a colour: a1 and a3 first, the most apart in every palette */
const SWEEP: FigureColor[] = ['a1', 'a3', 'a2', 'accent'];
const COLORS: FigureColor[] = ['a1', 'a2', 'a3', 'accent', 'ink', 'muted'];
const TYPES: Record<string, string[]> = {
	function: ['fn', 'domain', 'open', 'closed'],
	parametric: ['x', 'y', 't'],
	point: ['at', 'open'],
	vline: ['x'],
	hline: ['y'],
	vector: ['to', 'from'],
	segment: ['from', 'to'],
	line: ['through'],
	polygon: ['points'],
	circle: ['center', 'r'],
	area: ['under', 'between', 'from', 'to'],
	tangent: ['fn', 'at'],
	secant: ['fn', 'at'],
	text: ['at', 'text'],
	angle: ['at', 'from', 'to']
};
const COMMON = ['type', 'label', 'color', 'dashed'];
const TOP = ['kind', 'title', 'caption', 'x', 'y', 'grid', 'axes', 'aspect', 'items', 'points', 'intervals', 'sliders'];

const fail = (msg: string): never => {
	throw new Error(msg);
};

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);

function known(o: Obj, fields: string[], what: string) {
	for (const k of Object.keys(o)) if (!fields.includes(k)) fail(`unknown field \`${k}\`; ${what} takes ${fields.filter((f) => f !== 'type').join(', ')}`);
}

/**
 * Where a dot at `x` sits on a curve: its value there, or, where it is undefined (a hole like (x^2-4)/(x-2) at 2, a
 * domain end), its limit from inside [lo, hi]. `null` at a pole or a jump: no one place for the dot. The server's
 * `dot_y` does the same.
 */
export function dotY(f: (x: number) => number, x: number, [lo, hi]: [number, number]): number | null {
	const y = f(x);
	if (Number.isFinite(y)) return y;
	const near = (a: number, b: number) => Math.abs(a - b) <= 1e-3 * Math.max(Math.abs(a), 1);
	const h = 1e-6 * Math.max(Math.abs(x), 1);
	// a one-sided limit: two steps in, settled on one value
	const side = (d: number) => {
		if (!(x + 2 * d >= lo && x + 2 * d <= hi)) return null;
		const a = f(x + d);
		const b = f(x + 2 * d);
		return Number.isFinite(a) && Number.isFinite(b) && near(a, b) ? a : null;
	};
	const l = side(-h);
	const r = side(h);
	if (l !== null && r !== null) return near(l, r) ? (l + r) / 2 : null;
	return l ?? r;
}

/** Expressions over the sliders (and `x` or `t` for curves). */
class Scope {
	readonly names: string[];
	readonly vals: number[];
	constructor(names: string[], vals: number[]) {
		this.names = names;
		this.vals = vals;
	}

	compile(field: string, src: string, vars: string[]): Compiled {
		try {
			return parse(src, [...vars, ...this.names]);
		} catch (e) {
			if (e instanceof ExprError) fail(`\`${field}\` = "${src}": ${e.message}`);
			throw e;
		}
	}

	/** A coordinate: a number or an expression of the sliders, finite at their starting values. */
	num(field: string, v: unknown): Num {
		let f: Num;
		if (typeof v === 'number') {
			const n = v;
			f = () => n;
		} else if (typeof v === 'string') f = this.compile(field, v, []);
		else return fail(`\`${field}\` must be a number or an expression`);
		const at = f(this.vals);
		if (!Number.isFinite(at)) fail(`\`${field}\` = ${JSON.stringify(v)} is not a finite number`);
		return f;
	}

	point(field: string, v: unknown): P {
		if (!Array.isArray(v) || v.length !== 2) return fail(`\`${field}\` must be a point [x, y]`);
		return [this.num(`${field}[0]`, v[0]), this.num(`${field}[1]`, v[1])];
	}

	curve(field: string, v: unknown, x: string): Curve {
		if (typeof v !== 'string') return fail(`\`${field}\` must be an expression in ${x}, like "x^2"`);
		const f = this.compile(field, v, [x]);
		const buf = new Float64Array(this.names.length + 1);
		return (xv, s) => {
			buf[0] = xv;
			for (let i = 0; i < s.length; i++) buf[i + 1] = s[i];
			return f(buf);
		};
	}

	range(field: string, v: unknown): [Num, Num] {
		const [a, b] = this.point(field, v);
		if (!(a(this.vals) < b(this.vals))) fail(`\`${field}\` must be [min, max] with min < max`);
		return [a, b];
	}
}

function str(v: unknown, field: string): string {
	if (v === undefined || v === null) return '';
	if (typeof v !== 'string') fail(`\`${field}\` must be text`);
	return v as string;
}

function color(v: unknown, fallback: FigureColor): FigureColor {
	if (v === undefined || v === null) return fallback;
	if (!COLORS.includes(v as FigureColor)) fail(`\`color\` must be one of ${COLORS.join(', ')}, not ${JSON.stringify(v)}`);
	return v as FigureColor;
}

function sliders(v: unknown): Slider[] {
	if (v === undefined || v === null) return [];
	if (!Array.isArray(v)) return fail('`sliders` must be a list');
	if (v.length > 6) fail('at most 6 sliders');
	const out: Slider[] = [];
	v.forEach((raw: unknown, i) => {
		if (!isObj(raw)) fail(`slider ${i + 1} must be an object {name, min, max}`);
		const s = raw as FigureSlider;
		const at = `slider ${i + 1} \`${String(s.name)}\``;
		known(raw as Obj, ['name', 'min', 'max', 'step', 'value', 'label'], 'a slider');
		if (typeof s.name !== 'string' || !/^[A-Za-z_][A-Za-z0-9_]*$/.test(s.name)) fail(`${at}: a name is letters, digits and _ starting with a letter (like h, c, a1)`);
		if ([...FUNCTIONS, ...CONSTANTS, 'x', 't'].includes(s.name)) fail(`${at}: \`${s.name}\` is taken (functions, pi, e, x and t); pick another name`);
		if (out.some((o) => o.name === s.name)) fail(`${at}: two sliders are called \`${s.name}\``);
		if (!(typeof s.min === 'number' && typeof s.max === 'number' && s.min < s.max)) fail(`${at}: needs min < max`);
		const step = s.step ?? (s.max - s.min) / 100;
		if (!(step > 0)) fail(`${at}: \`step\` must be positive`);
		const value = s.value ?? s.min;
		if (!(value >= s.min && value <= s.max)) fail(`${at}: \`value\` ${value} is outside [${s.min}, ${s.max}]`);
		out.push({ name: s.name, label: str(s.label, 'label') || `$${s.name}$`, min: s.min, max: s.max, step, value });
	});
	return out;
}

function item(raw: unknown, scope: Scope, next: () => FigureColor): Item {
	if (!isObj(raw)) return fail('an item is an object like {"type": "function", "fn": "x^2"}');
	const type = raw.type;
	if (typeof type !== 'string') return fail(`every item needs a \`type\`: one of ${Object.keys(TYPES).join(', ')}`);
	const fields = TYPES[type];
	if (!fields) return fail(`unknown type \`${type}\`; types are ${Object.keys(TYPES).join(', ')}`);
	known(raw, [...fields, ...COMMON], `\`${type}\``);
	const optional = ['domain', 'open', 'closed', 'from', 'under', 'between'];
	for (const f of fields) if (raw[f] === undefined && !optional.includes(f)) fail(`missing field \`${f}\``);
	if (type === 'segment' && raw.from === undefined) fail('missing field `from`');
	if (type === 'area' && raw.from === undefined) fail('missing field `from`');
	if (type === 'angle' && raw.from === undefined) fail('missing field `from`');
	let shape: Shape;
	const c = raw;
	switch (type) {
		case 'function': {
			const f = scope.curve('fn', c.fn, 'x');
			const domain = c.domain == null ? null : scope.range('domain', c.domain);
			// a dot may sit off the window, but not off the curve's own domain
			const bounds: [number, number] = domain ? [domain[0](scope.vals), domain[1](scope.vals)] : [-Infinity, Infinity];
			const dots: { x: Num; open: boolean }[] = [];
			for (const name of ['open', 'closed'] as const) {
				const list = c[name];
				if (list == null) continue;
				if (!Array.isArray(list)) fail(`\`${name}\` must be a list of x values, like [3]`);
				(list as unknown[]).forEach((raw, i) => {
					const field = `${name}[${i}]`;
					const x = scope.num(field, raw);
					const xv = x(scope.vals);
					if (!(xv >= bounds[0] && xv <= bounds[1])) fail(`\`${field}\` x = ${xv} is outside the domain [${bounds[0]}, ${bounds[1]}]`);
					if (dotY((u) => f(u, scope.vals), xv, bounds) === null)
						fail(`\`${field}\` x = ${xv}: \`fn\` = "${c.fn}" has no value there, and no limit to put a dot at`);
					dots.push({ x, open: name === 'open' });
				});
			}
			shape = { type, f, domain, dots };
			break;
		}
		case 'parametric':
			shape = { type, x: scope.curve('x', c.x, 't'), y: scope.curve('y', c.y, 't'), t: scope.range('t', c.t) };
			break;
		case 'point':
			if (c.open != null && typeof c.open !== 'boolean') fail('`open` is true or false');
			shape = { type, at: scope.point('at', c.at), open: c.open === true };
			break;
		case 'vline':
			shape = { type, x: scope.num('x', c.x) };
			break;
		case 'hline':
			shape = { type, y: scope.num('y', c.y) };
			break;
		case 'vector':
			shape = { type, to: scope.point('to', c.to), from: c.from == null ? null : scope.point('from', c.from) };
			break;
		case 'segment':
			shape = { type, from: scope.point('from', c.from), to: scope.point('to', c.to) };
			break;
		case 'line': {
			if (!Array.isArray(c.through) || c.through.length !== 2) return fail('`through` must be two points [[x1, y1], [x2, y2]]');
			shape = { type, through: [scope.point('through[0]', c.through[0]), scope.point('through[1]', c.through[1])] };
			break;
		}
		case 'polygon': {
			if (!Array.isArray(c.points) || c.points.length < 3 || c.points.length > 200) return fail('`points` needs 3 to 200 points');
			shape = { type, points: c.points.map((p: unknown, i: number) => scope.point(`points[${i}]`, p)) };
			break;
		}
		case 'circle': {
			const r = scope.num('r', c.r);
			if (!(r(scope.vals) > 0)) fail('`r` must be positive');
			shape = { type, center: scope.point('center', c.center), r };
			break;
		}
		case 'area': {
			const from = scope.num('from', c.from);
			const to = scope.num('to', c.to);
			if (c.under != null && c.between == null) shape = { type, top: scope.curve('under', c.under, 'x'), bottom: null, from, to };
			else if (c.under == null && Array.isArray(c.between) && c.between.length === 2)
				shape = { type, top: scope.curve('between[0]', c.between[0], 'x'), bottom: scope.curve('between[1]', c.between[1], 'x'), from, to };
			else return fail('give exactly one of `under` (a function) or `between` ([top, bottom])');
			break;
		}
		case 'tangent':
			shape = { type, f: scope.curve('fn', c.fn, 'x'), at: scope.num('at', c.at) };
			break;
		case 'secant': {
			if (!Array.isArray(c.at) || c.at.length !== 2) return fail('`at` must be two x values [a, b]');
			shape = { type, f: scope.curve('fn', c.fn, 'x'), at: [scope.num('at[0]', c.at[0]), scope.num('at[1]', c.at[1])] };
			break;
		}
		case 'text':
			shape = { type, at: scope.point('at', c.at), text: str(c.text, 'text') };
			break;
		default:
			shape = { type: 'angle', at: scope.point('at', c.at), from: scope.point('from', c.from), to: scope.point('to', c.to) };
	}
	const inkish = shape.type === 'point' || shape.type === 'text';
	const quiet = shape.type === 'angle' || shape.type === 'vline' || shape.type === 'hline';
	const fallback: FigureColor = inkish ? 'ink' : quiet ? 'muted' : next();
	const label = str(c.label, 'label');
	const what =
		typeof c.fn === 'string'
			? `${type} y = ${c.fn}`
			: typeof c.under === 'string'
				? `area under y = ${c.under}`
				: type === 'vline'
					? `line x = ${c.x}`
					: type === 'hline'
						? `line y = ${c.y}`
						: type;
	const alt = label ? `${what}, ${label.replace(/\$/g, '')}` : what;
	return { shape, label, color: color(c.color, fallback), dashed: c.dashed === true, alt };
}

/** Reads a ```figure block's JSON. Throws an `Error` whose message says what is wrong and where. */
export function load(src: string): Model {
	let raw: unknown;
	try {
		raw = JSON.parse(src);
	} catch (e) {
		return fail(`not valid JSON: ${(e as Error).message}`);
	}
	if (!isObj(raw)) return fail('a figure is one JSON object, like {"items": [{"type": "function", "fn": "x^2"}]}');
	const spec = raw as Figure & Obj;
	known(spec, TOP, 'a figure');
	const kind = spec.kind ?? 'plot';
	if (kind !== 'plot' && kind !== 'numberline') fail('`kind` is "plot" or "numberline"');
	const sl = sliders(spec.sliders);
	const scope = new Scope(
		sl.map((s) => s.name),
		sl.map((s) => s.value)
	);
	let turn = 0;
	const next = () => SWEEP[turn++ % SWEEP.length];
	const items: Item[] = [];
	const rawItems = spec.items ?? [];
	if (!Array.isArray(rawItems)) fail('`items` must be a list');
	if (rawItems.length > 60) fail('at most 60 items');
	rawItems.forEach((r: unknown, i: number) => {
		try {
			items.push(item(r, scope, next));
		} catch (e) {
			const t = isObj(r) && typeof r.type === 'string' ? ` \`${r.type}\`` : '';
			fail(`item ${i + 1}${t}: ${(e as Error).message}`);
		}
	});
	const list = (v: unknown, what: string): unknown[] => {
		if (v == null) return [];
		if (!Array.isArray(v)) return fail(`\`${what}\` must be a list`);
		return v;
	};
	const points: Mark[] = list(spec.points, 'points').map((p, i) => {
		if (!isObj(p)) return fail(`point ${i + 1} must be an object {at}`);
		known(p, ['at', 'open', 'label', 'color'], 'a point');
		return { at: scope.num(`point ${i + 1} at`, p.at), open: p.open === true, label: str(p.label, 'label'), color: color(p.color, 'ink') };
	});
	const intervals: Interval[] = list(spec.intervals, 'intervals').map((p, i) => {
		if (!isObj(p)) return fail(`interval ${i + 1} must be an object {from, to, ends}`);
		known(p, ['from', 'to', 'ends', 'label', 'color'], 'an interval');
		const ends = (p.ends ?? '[]') as FigureEnds;
		if (!['[]', '[)', '(]', '()'].includes(ends)) fail(`interval ${i + 1}: \`ends\` is one of "[]", "[)", "(]", "()"`);
		return {
			from: p.from == null ? null : scope.num(`interval ${i + 1} from`, p.from),
			to: p.to == null ? null : scope.num(`interval ${i + 1} to`, p.to),
			ends,
			label: str(p.label, 'label'),
			color: color(p.color, next())
		};
	});
	if (kind === 'numberline') {
		if (items.length) fail('a number line draws `points` and `intervals`, not `items`');
		if (!points.length && !intervals.length) fail('a number line needs `points` or `intervals`');
	} else {
		if (points.length || intervals.length) fail('`points` and `intervals` belong to a number line ("kind": "numberline")');
		if (!items.length) fail('a figure needs at least one item in `items`');
	}
	const aspect = spec.aspect ?? null;
	if (aspect !== null && !(typeof aspect === 'number' && aspect >= 0.2 && aspect <= 5)) fail('`aspect` (width over height) must be between 0.2 and 5');
	return {
		kind,
		title: str(spec.title, 'title'),
		caption: str(spec.caption, 'caption'),
		x: spec.x == null ? null : scope.range('x', spec.x as FigureExpr[]),
		y: spec.y == null ? null : scope.range('y', spec.y as FigureExpr[]),
		grid: spec.grid === true,
		axes: spec.axes !== false,
		aspect,
		items,
		points,
		intervals,
		sliders: sl,
		geometry: items.some((it) => ['vector', 'circle', 'polygon', 'angle'].includes(it.shape.type))
	};
}

// ───────────────────────────── the window ─────────────────────────────

export type Frame = { x0: number; x1: number; y0: number; y1: number; aspect: number };

/** Every point an item pins down, for fitting the window. */
function anchors(it: Item, s: ArrayLike<number>): [number, number][] {
	const sh = it.shape;
	const p = (q: P): [number, number] => [q[0](s), q[1](s)];
	switch (sh.type) {
		case 'point':
		case 'text':
			return [p(sh.at)];
		case 'vline':
			return [[sh.x(s), NaN]];
		case 'hline':
			return [[NaN, sh.y(s)]];
		case 'vector':
			return [p(sh.to), sh.from ? p(sh.from) : [0, 0]];
		case 'segment':
			return [p(sh.from), p(sh.to)];
		case 'line':
			return [p(sh.through[0]), p(sh.through[1])];
		case 'polygon':
			return sh.points.map(p);
		case 'angle':
			return [p(sh.at), p(sh.from), p(sh.to)];
		case 'circle': {
			const [cx, cy] = p(sh.center);
			const r = sh.r(s);
			return [
				[cx - r, cy - r],
				[cx + r, cy + r]
			];
		}
		case 'tangent':
			return [[sh.at(s), sh.f(sh.at(s), s)]];
		case 'secant':
			return sh.at.map((a) => [a(s), sh.f(a(s), s)] as [number, number]);
		case 'area':
			return [
				[sh.from(s), 0],
				[sh.to(s), 0]
			];
		case 'function':
			return sh.domain ? [[sh.domain[0](s), NaN] as [number, number], [sh.domain[1](s), NaN]] : [];
		case 'parametric': {
			const out: [number, number][] = [];
			const [a, b] = [sh.t[0](s), sh.t[1](s)];
			for (let i = 0; i <= 64; i++) {
				const t = a + ((b - a) * i) / 64;
				out.push([sh.x(t, s), sh.y(t, s)]);
			}
			return out;
		}
	}
}

/** [lo, hi] padded, reaching to 0 when 0 is near, never empty. */
function span(vals: number[], fallback: [number, number]): [number, number] {
	const v = vals.filter(Number.isFinite);
	if (!v.length) return fallback;
	let lo = Math.min(...v);
	let hi = Math.max(...v);
	const w = hi - lo;
	if (lo > 0 && lo <= Math.max(w, 1) * 0.6) lo = 0;
	if (hi < 0 && -hi <= Math.max(w, 1) * 0.6) hi = 0;
	if (hi - lo < 1e-9) {
		lo -= 1;
		hi += 1;
	}
	const pad = (hi - lo) * 0.08;
	return [lo - pad, hi + pad];
}

/** The window: given ranges as they are, the rest fitted to the items at the sliders' starting values. */
export function fit(m: Model): Frame {
	const s = m.sliders.map((x) => x.value);
	if (m.kind === 'numberline') {
		const xs = [...m.points.map((p) => p.at(s)), ...m.intervals.flatMap((iv) => [iv.from?.(s), iv.to?.(s)].filter((v): v is number => v !== undefined))];
		const [x0, x1] = m.x ? [m.x[0](s), m.x[1](s)] : span(xs, [-5, 5]);
		return { x0, x1, y0: -1, y1: 1, aspect: 6 };
	}
	const pts = m.items.flatMap((it) => anchors(it, s));
	let [x0, x1] = m.x ? [m.x[0](s), m.x[1](s)] : span(pts.map((p) => p[0]), [-5, 5]);
	// only whole curves and lines across: the usual window, widened to any line's place
	if (!m.x && m.items.every((it) => (it.shape.type === 'function' && !it.shape.domain) || it.shape.type === 'vline' || it.shape.type === 'hline')) {
		const xs = pts.map((p) => p[0]).filter(Number.isFinite);
		[x0, x1] = [Math.min(-5, ...xs.map((x) => x - 1)), Math.max(5, ...xs.map((x) => x + 1))];
	}
	let y0: number;
	let y1: number;
	if (m.y) [y0, y1] = [m.y[0](s), m.y[1](s)];
	else {
		// curves count by their middle 90% so an asymptote doesn't flatten everything else
		const ys = pts.map((p) => p[1]);
		const curve: number[] = [];
		for (const it of m.items) {
			const sh = it.shape;
			const f = sh.type === 'function' || sh.type === 'tangent' ? sh.f : sh.type === 'area' ? sh.top : null;
			if (!f || sh.type === 'tangent') continue;
			const [a, b] = sh.type === 'function' && sh.domain ? [sh.domain[0](s), sh.domain[1](s)] : sh.type === 'area' ? [sh.from(s), sh.to(s)] : [x0, x1];
			for (let i = 0; i <= 200; i++) curve.push(f(a + ((b - a) * i) / 200, s));
			if (sh.type === 'area' && sh.bottom) for (let i = 0; i <= 200; i++) curve.push(sh.bottom(a + ((b - a) * i) / 200, s));
		}
		const fin = curve.filter(Number.isFinite).sort((p, q) => p - q);
		if (fin.length) ys.push(fin[Math.floor(fin.length * 0.05)], fin[Math.ceil(fin.length * 0.95) - 1]);
		[y0, y1] = span(ys, [-5, 5]);
	}
	let aspect = m.aspect ?? (m.geometry ? (x1 - x0) / (y1 - y0) : 1.6);
	if (m.geometry && m.aspect === null) {
		// equal scales: a circle is round and a right angle looks right; the shorter side grows to fit
		aspect = Math.min(2, Math.max(0.8, aspect));
		const xs = x1 - x0;
		const ysp = y1 - y0;
		if (xs / ysp < aspect) {
			const grow = (ysp * aspect - xs) / 2;
			x0 -= grow;
			x1 += grow;
		} else {
			const grow = (xs / aspect - ysp) / 2;
			y0 -= grow;
			y1 += grow;
		}
	}
	return { x0, x1, y0, y1, aspect };
}

// ───────────────────────────── drawing ─────────────────────────────

/** A label to place: its item (`key`), and the spots it may take, nearest its item first (place.ts picks one). */
export type Label = { key: number; text: string; color: FigureColor; cands: Cand[] };
export type Prim =
	| { k: 'stroke'; d: string; color: FigureColor; dashed: boolean; width?: number }
	| { k: 'solid'; d: string; color: FigureColor }
	| { k: 'dither'; d: string; color: FigureColor }
	| { k: 'dot'; x: number; y: number; color: FigureColor; open: boolean };
/** `strokes`: everything drawn as a line, as polylines, for labels to keep off. */
export type Drawing = { prims: Prim[]; labels: Label[]; strokes: number[][] };

const f2 = (n: number) => Math.round(n * 10) / 10;
/** a dot's radius, px */
export const DOT = 3.5;
/** how far a label sits off its point, px */
const GAP = 7;

/** An arrowhead at (x2, y2) pointing away from (x1, y1), and the shaft stopping at its base. */
function arrow(x1: number, y1: number, x2: number, y2: number, size = 9): { shaft: string; head: string } {
	const len = Math.hypot(x2 - x1, y2 - y1);
	if (len < 0.5) return { shaft: '', head: '' };
	const ux = (x2 - x1) / len;
	const uy = (y2 - y1) / len;
	const s = Math.min(size, len * 0.6);
	const bx = x2 - ux * s;
	const by = y2 - uy * s;
	const w = s * 0.42;
	return {
		shaft: `M${f2(x1)} ${f2(y1)}L${f2(bx + ux * 1)} ${f2(by + uy * 1)}`,
		head: `M${f2(x2)} ${f2(y2)}L${f2(bx - uy * w)} ${f2(by + ux * w)}L${f2(bx + uy * w)} ${f2(by - ux * w)}Z`
	};
}

/** The visible stretch of the line through two pixel points, clipped to the box (with a margin), as [x1, y1, x2, y2]. */
function clipLine(ax: number, ay: number, bx: number, by: number, v: View): number[] | null {
	const dx = bx - ax;
	const dy = by - ay;
	const m = 4;
	let t0 = -Infinity;
	let t1 = Infinity;
	const edge = (p: number, q: number) => {
		if (Math.abs(p) < 1e-12) return q >= 0;
		const r = q / p;
		if (p < 0) t0 = Math.max(t0, r);
		else t1 = Math.min(t1, r);
		return true;
	};
	if (!(edge(-dx, ax + m) && edge(dx, v.w + m - ax) && edge(-dy, ay + m) && edge(dy, v.h + m - ay)) || t0 > t1) return null;
	return [ax + t0 * dx, ay + t0 * dy, ax + t1 * dx, ay + t1 * dy];
}

const pathLine = (l: number[]) => `M${f2(l[0])} ${f2(l[1])}L${f2(l[2])} ${f2(l[3])}`;

/** The eight spots around a point, `r` px off it: up and right first. */
function around(x: number, y: number, r = GAP): Cand[] {
	const d = r * 0.71;
	return [
		{ x: x + d, y: y - d, ax: 1, ay: -1 },
		{ x: x + r, y, ax: 1, ay: 0 },
		{ x, y: y - r, ax: 0, ay: -1 },
		{ x: x - d, y: y - d, ax: -1, ay: -1 },
		{ x: x + d, y: y + d, ax: 1, ay: 1 },
		{ x: x - r, y, ax: -1, ay: 0 },
		{ x, y: y + r, ax: 0, ay: 1 },
		{ x: x - d, y: y + d, ax: -1, ay: 1 }
	];
}

/** Spots along a curve: `n` of its points inside the box, from its right end back, each with the eight around it. */
function along(runs: number[][], v: View, n = 8): Cand[] {
	const pts: number[] = [];
	for (const r of runs)
		for (let i = 0; i < r.length; i += 2) {
			// straight stretches (lines, segments) are split so spots spread along them too
			const steps = i ? Math.max(1, Math.ceil(Math.hypot(r[i] - r[i - 2], r[i + 1] - r[i - 1]) / 12)) : 1;
			for (let k = 1; k <= steps; k++) {
				const x = i ? r[i - 2] + ((r[i] - r[i - 2]) * k) / steps : r[i];
				const y = i ? r[i - 1] + ((r[i + 1] - r[i - 1]) * k) / steps : r[i + 1];
				if (x >= 0 && x <= v.w && y >= 0 && y <= v.h) pts.push(x, y);
			}
		}
	const count = pts.length / 2;
	if (!count) return [];
	const out: Cand[] = [];
	for (let k = 0; k < Math.min(n, count); k++) {
		const i = Math.round((count - 1) * (1 - k / Math.max(1, n - 1))) * 2;
		out.push(...around(pts[i], pts[i + 1]));
	}
	return out;
}

/** A spot at a point and nudges away from it, the label centred on each: for text and labels inside a region. */
function centred(x: number, y: number): Cand[] {
	const out: Cand[] = [{ x, y, ax: 0, ay: 0 }];
	for (const r of [10, 20, 32]) for (const c of around(x, y, r)) out.push({ x: c.x, y: c.y, ax: 0, ay: 0 });
	return out;
}

/** A dot as a small square outline, so labels keep off it. */
const dotStroke = (x: number, y: number) => [x - DOT, y - DOT, x + DOT, y - DOT, x + DOT, y + DOT, x - DOT, y + DOT, x - DOT, y - DOT];

/** What to draw for the current slider values `s`, in the pixel box `v`. */
export function draw(m: Model, v: View, s: ArrayLike<number>): Drawing {
	const prims: Prim[] = [];
	const labels: Label[] = [];
	const strokes: number[][] = [];
	const X = (x: number) => px(v, x);
	const Y = (y: number) => py(v, y);
	const P = (q: P): [number, number] => [X(q[0](s)), Y(q[1](s))];
	const ok = (...n: number[]) => n.every(Number.isFinite);
	/** a curve at the current sliders */
	const at = (f: Curve) => (x: number) => f(x, s);
	const fills: Prim[] = [];
	/** dots go on top of every line, so a hollow one stays hollow */
	const dots: Prim[] = [];
	m.items.forEach((it, key) => {
		const { shape: sh, color, dashed, label } = it;
		const put = (cands: Cand[], text = label) => {
			if (text) labels.push({ key, text, color, cands });
		};
		const line = (l: number[] | null, width: number) => {
			if (!l) return;
			prims.push({ k: 'stroke', d: pathLine(l), color, dashed, width });
			strokes.push(l);
		};
		const dot = (x: number, y: number, open = false) => {
			dots.push({ k: 'dot', x, y, color, open });
			strokes.push(dotStroke(x, y));
		};
		switch (sh.type) {
			case 'function': {
				const lo = sh.domain ? sh.domain[0](s) : -Infinity;
				const hi = sh.domain ? sh.domain[1](s) : Infinity;
				for (const d of sh.dots) {
					const x = d.x(s);
					const y = x >= lo && x <= hi ? dotY(at(sh.f), x, [lo, hi]) : null;
					if (y !== null && ok(X(x), Y(y))) dot(X(x), Y(y), d.open);
				}
				const [a, b] = [Math.max(v.x0, lo), Math.min(v.x1, hi)];
				if (!(a < b)) break;
				const runs = sampleFunction(at(sh.f), a, b, v);
				prims.push({ k: 'stroke', d: pathOf(runs), color, dashed, width: 1.75 });
				strokes.push(...runs);
				put(along(runs, v, 10));
				break;
			}
			case 'parametric': {
				const runs = sampleParametric(at(sh.x), at(sh.y), sh.t[0](s), sh.t[1](s), v);
				prims.push({ k: 'stroke', d: pathOf(runs), color, dashed, width: 1.75 });
				strokes.push(...runs);
				put(along(runs, v, 10));
				break;
			}
			case 'point': {
				const [x, y] = P(sh.at);
				if (!ok(x, y)) break;
				dot(x, y, sh.open);
				put(around(x, y, GAP + 2));
				break;
			}
			case 'vline': {
				const x = X(sh.x(s));
				if (!ok(x)) break;
				line([x, 0, x, v.h], 1.25);
				// beside its top or bottom end, then beside it further in
				const beside = (y: number, ay: -1 | 0 | 1): Cand[] => [
					{ x: x + 4, y, ax: 1, ay },
					{ x: x - 4, y, ax: -1, ay }
				];
				put([...beside(4, 1), ...beside(v.h - 4, -1), ...[0.25, 0.5, 0.75].flatMap((t) => beside(t * v.h, 0))]);
				break;
			}
			case 'hline': {
				const y = Y(sh.y(s));
				if (!ok(y)) break;
				line([0, y, v.w, y], 1.25);
				// along the line from its right end, above it then below
				put(
					[1, 0.75, 0.5, 0.25, 0].flatMap((t): Cand[] => {
						const x = 4 + t * (v.w - 8);
						const ax = t >= 0.5 ? -1 : 1;
						return [
							{ x, y: y - 4, ax, ay: -1 },
							{ x, y: y + 4, ax, ay: 1 }
						];
					})
				);
				break;
			}
			case 'vector': {
				const [x1, y1] = sh.from ? P(sh.from) : [X(0), Y(0)];
				const [x2, y2] = P(sh.to);
				if (!ok(x1, y1, x2, y2)) break;
				const { shaft, head } = arrow(x1, y1, x2, y2);
				if (shaft) prims.push({ k: 'stroke', d: shaft, color, dashed, width: 1.75 }, { k: 'solid', d: head, color });
				strokes.push([x1, y1, x2, y2]);
				// beside its middle first, then by its tip
				put([...around((x1 + x2) / 2, (y1 + y2) / 2, GAP + 2), ...around(x2, y2, GAP + 4)]);
				break;
			}
			case 'segment': {
				const [x1, y1] = P(sh.from);
				const [x2, y2] = P(sh.to);
				if (!ok(x1, y1, x2, y2)) break;
				line([x1, y1, x2, y2], 1.5);
				put(along([[x1, y1, (x1 + x2) / 2, (y1 + y2) / 2, x2, y2]], v, 3));
				break;
			}
			case 'line': {
				const [ax, ay] = P(sh.through[0]);
				const [bx, by] = P(sh.through[1]);
				if (!ok(ax, ay, bx, by) || (ax === bx && ay === by)) break;
				const l = clipLine(ax, ay, bx, by, v);
				line(l, 1.25);
				if (l) put(along([[l[0], l[1], (l[0] + l[2]) / 2, (l[1] + l[3]) / 2, l[2], l[3]]], v, 6));
				break;
			}
			case 'polygon': {
				const pts = sh.points.map(P);
				if (!pts.every(([x, y]) => ok(x, y))) break;
				const d = pts.map(([x, y], i) => `${i ? 'L' : 'M'}${f2(x)} ${f2(y)}`).join('') + 'Z';
				fills.push({ k: 'dither', d, color });
				prims.push({ k: 'stroke', d, color, dashed, width: 1.5 });
				strokes.push([...pts.flat(), ...pts[0]]);
				const cx = pts.reduce((a, p) => a + p[0], 0) / pts.length;
				const cy = pts.reduce((a, p) => a + p[1], 0) / pts.length;
				put(centred(cx, cy));
				break;
			}
			case 'circle': {
				const [cx, cy] = P(sh.center);
				const r = sh.r(s);
				const rx = Math.abs(X(r) - X(0));
				const ry = Math.abs(Y(r) - Y(0));
				if (!ok(cx, cy, rx, ry) || r <= 0) break;
				prims.push({ k: 'stroke', d: `M${f2(cx - rx)} ${f2(cy)}a${f2(rx)} ${f2(ry)} 0 1 0 ${f2(2 * rx)} 0a${f2(rx)} ${f2(ry)} 0 1 0 ${f2(-2 * rx)} 0Z`, color, dashed, width: 1.5 });
				const ring: number[] = [];
				for (let i = 0; i <= 48; i++) ring.push(cx + rx * Math.cos((i / 48) * 2 * Math.PI), cy + ry * Math.sin((i / 48) * 2 * Math.PI));
				strokes.push(ring);
				// outside the ring, from its upper right round
				const cands: Cand[] = [];
				for (const t of [-0.25, 0, -0.5, 0.25, -0.75, 0.5, 0.75, 1]) {
					const ang = t * Math.PI;
					cands.push(...around(cx + rx * Math.cos(ang), cy + ry * Math.sin(ang)).filter((c) => (c.x - cx) * Math.cos(ang) + (c.y - cy) * Math.sin(ang) > 0));
				}
				put(cands);
				break;
			}
			case 'area': {
				const a = sh.from(s);
				const b = sh.to(s);
				const lo = Math.max(v.x0, Math.min(a, b));
				const hi = Math.min(v.x1, Math.max(a, b));
				if (!(lo < hi)) break;
				const top = at(sh.top);
				const bottom = sh.bottom ? at(sh.bottom) : () => 0;
				const d = regionPath(top, bottom, lo, hi, v);
				if (d) fills.push({ k: 'dither', d, color });
				// the ends of the region, as hairlines
				for (const x of [lo, hi]) {
					const t = top(x);
					const u = bottom(x);
					if (ok(t, u)) line([X(x), Y(t), X(x), Y(u)], 1);
				}
				// inside the region, from its middle outwards
				const cands: Cand[] = [];
				for (const f of [0.5, 0.38, 0.62, 0.25, 0.75]) {
					const x = lo + (hi - lo) * f;
					const t = top(x);
					const u = bottom(x);
					if (ok(t, u)) cands.push({ x: X(x), y: (Y(t) + Y(u)) / 2, ax: 0, ay: 0 }, { x: X(x), y: Y(t) * 0.3 + Y(u) * 0.7, ax: 0, ay: 0 });
				}
				put(cands);
				break;
			}
			case 'tangent': {
				const a = sh.at(s);
				const y = sh.f(a, s);
				const h = 1e-5 * Math.max(1, Math.abs(a));
				const slope = (sh.f(a + h, s) - sh.f(a - h, s)) / (2 * h);
				if (!ok(y, slope)) break;
				const l = clipLine(X(a), Y(y), X(a + 1), Y(y + slope), v);
				line(l, 1.25);
				dot(X(a), Y(y));
				if (l) put(along([[l[0], l[1], X(a), Y(y), l[2], l[3]]], v, 7));
				break;
			}
			case 'secant': {
				const [a, b] = [sh.at[0](s), sh.at[1](s)];
				const [ya, yb] = [sh.f(a, s), sh.f(b, s)];
				if (!ok(ya, yb)) break;
				const l = Math.abs(b - a) > 1e-12 ? clipLine(X(a), Y(ya), X(b), Y(yb), v) : null;
				line(l, 1.25);
				dot(X(a), Y(ya));
				dot(X(b), Y(yb));
				put([...around(X(b), Y(yb), GAP + 2), ...(l ? along([[l[0], l[1], l[2], l[3]]], v, 6) : [])]);
				break;
			}
			case 'text': {
				const [x, y] = P(sh.at);
				if (ok(x, y)) put(centred(x, y), sh.text);
				break;
			}
			case 'angle': {
				const [vx, vy] = P(sh.at);
				const [ax, ay] = P(sh.from);
				const [bx, by] = P(sh.to);
				if (!ok(vx, vy, ax, ay, bx, by)) break;
				const t1 = Math.atan2(ay - vy, ax - vx);
				let t2 = Math.atan2(by - vy, bx - vx);
				let sweep = t2 - t1;
				while (sweep <= -Math.PI) sweep += 2 * Math.PI;
				while (sweep > Math.PI) sweep -= 2 * Math.PI;
				t2 = t1 + sweep;
				const r = Math.min(18, Math.hypot(ax - vx, ay - vy) * 0.4, Math.hypot(bx - vx, by - vy) * 0.4);
				const pt = (t: number, rr = r): [number, number] => [vx + rr * Math.cos(t), vy + rr * Math.sin(t)];
				let d: string;
				const arc: number[] = [];
				if (Math.abs(Math.abs(sweep) - Math.PI / 2) < 0.01) {
					// a right angle: the little square
					const q = r * 0.7;
					const [p1x, p1y] = pt(t1, q);
					const [p2x, p2y] = pt(t2, q);
					d = `M${f2(p1x)} ${f2(p1y)}L${f2(p1x + p2x - vx)} ${f2(p1y + p2y - vy)}L${f2(p2x)} ${f2(p2y)}`;
					arc.push(p1x, p1y, p1x + p2x - vx, p1y + p2y - vy, p2x, p2y);
				} else {
					const [p1x, p1y] = pt(t1);
					const [p2x, p2y] = pt(t2);
					d = `M${f2(p1x)} ${f2(p1y)}A${f2(r)} ${f2(r)} 0 0 ${sweep > 0 ? 1 : 0} ${f2(p2x)} ${f2(p2y)}`;
					for (let i = 0; i <= 8; i++) arc.push(...pt(t1 + (sweep * i) / 8));
				}
				prims.push({ k: 'stroke', d, color, dashed, width: 1.25 });
				strokes.push(arc);
				const mid = t1 + sweep / 2;
				put([12, 20, 30].map((k) => ({ x: pt(mid, r + k)[0], y: pt(mid, r + k)[1], ax: 0, ay: 0 }) as Cand));
				break;
			}
		}
	});
	return { prims: [...fills, ...prims, ...dots], labels, strokes };
}

/** A number line: intervals as bars along the axis, their ends and the points as open or closed dots. */
export function drawLine(m: Model, v: View, s: ArrayLike<number>, axisY: number): Drawing {
	const prims: Prim[] = [];
	const labels: Label[] = [];
	const strokes: number[][] = [];
	const X = (x: number) => px(v, x);
	/** above the axis at `x`, then a little to either side */
	const above = (x: number): Cand[] => [
		{ x, y: axisY - 8, ax: 0, ay: -1 },
		{ x: x + 4, y: axisY - 8, ax: 1, ay: -1 },
		{ x: x - 4, y: axisY - 8, ax: -1, ay: -1 }
	];
	m.intervals.forEach((iv, key) => {
		const a = iv.from ? iv.from(s) : -Infinity;
		const b = iv.to ? iv.to(s) : Infinity;
		if (!(a <= b)) return;
		// a ray runs into an arrowhead at the edge
		const xa = Number.isFinite(a) ? X(a) : 6;
		const xb = Number.isFinite(b) ? X(b) : v.w - 6;
		// an open end is a ring: the bar stops at its edge so the ring reads as empty
		const lo = Math.max(6, xa + (iv.ends[0] === '(' && Number.isFinite(a) ? DOT : 0));
		const hi = Math.min(v.w - 6, xb - (iv.ends[1] === ')' && Number.isFinite(b) ? DOT : 0));
		if (hi > lo) prims.push({ k: 'stroke', d: `M${f2(lo)} ${f2(axisY)}H${f2(hi)}`, color: iv.color, dashed: false, width: 3 });
		if (!Number.isFinite(a)) prims.push({ k: 'solid', d: arrow(14, axisY, 0, axisY, 11).head, color: iv.color });
		if (!Number.isFinite(b)) prims.push({ k: 'solid', d: arrow(v.w - 14, axisY, v.w, axisY, 11).head, color: iv.color });
		if (Number.isFinite(a)) prims.push({ k: 'dot', x: xa, y: axisY, color: iv.color, open: iv.ends[0] === '(' });
		if (Number.isFinite(b)) prims.push({ k: 'dot', x: xb, y: axisY, color: iv.color, open: iv.ends[1] === ')' });
		for (const [x, end] of [
			[xa, a],
			[xb, b]
		])
			if (Number.isFinite(end)) strokes.push(dotStroke(x, axisY));
		if (iv.label) {
			const mid = (Math.max(0, lo) + Math.min(v.w, hi)) / 2;
			labels.push({ key, text: iv.label, color: iv.color, cands: [0, -0.25, 0.25, -0.4, 0.4].flatMap((f) => above(mid + (hi - lo) * f)) });
		}
	});
	m.points.forEach((p, i) => {
		const x = X(p.at(s));
		if (!Number.isFinite(x)) return;
		prims.push({ k: 'dot', x, y: axisY, color: p.color, open: p.open });
		strokes.push(dotStroke(x, axisY));
		if (p.label) labels.push({ key: 1000 + i, text: p.label, color: p.color, cands: above(x) });
	});
	return { prims, labels, strokes };
}

/** The curves the pointer reads off: every function, as (x) → y at the current sliders. */
export function readable(m: Model): { f: Curve; color: FigureColor }[] {
	return m.items.flatMap((it) => (it.shape.type === 'function' ? [{ f: it.shape.f, color: it.color }] : []));
}
