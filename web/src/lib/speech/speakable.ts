/**
 * What the Cat tutor says aloud for a message: its Markdown as plain sentences (no symbols, no code, no diagrams)
 * and its maths as words a speech voice reads naturally ("x squared", "a over b").
 */

const GREEK = ['alpha', 'beta', 'gamma', 'delta', 'epsilon', 'varepsilon', 'zeta', 'eta', 'theta', 'vartheta', 'iota', 'kappa', 'lambda', 'mu', 'nu', 'xi', 'pi', 'rho', 'sigma', 'tau', 'upsilon', 'phi', 'varphi', 'chi', 'psi', 'omega'];

/** What a LaTeX command (its name) or a sign is called. */
const WORDS: Record<string, string> = {
	'=': 'equals',
	'+': 'plus',
	'-': 'minus',
	'<': 'is less than',
	'>': 'is greater than',
	'<=': 'is at most',
	'>=': 'is at least',
	'*': 'times',
	'/': 'over',
	'!': 'factorial',
	"'": 'prime',
	"''": 'double prime',
	"'''": 'triple prime',
	'~': '',
	'%': 'percent',
	div: 'divided by',
	pm: 'plus or minus',
	le: 'is at most',
	leq: 'is at most',
	ge: 'is at least',
	geq: 'is at least',
	ne: 'is not',
	neq: 'is not',
	approx: 'is about',
	Rightarrow: 'implies',
	Longrightarrow: 'implies',
	implies: 'implies',
	iff: 'if and only if',
	infty: 'infinity',
	partial: 'partial',
	nabla: 'del',
	in: 'in',
	cup: 'union',
	cap: 'intersected with',
	mid: 'such that',
	circ: 'composed with',
	langle: 'the vector',
	rangle: ',',
	sin: 'sine',
	cos: 'cosine',
	tan: 'tangent',
	sec: 'secant',
	csc: 'cosecant',
	cot: 'cotangent',
	arcsin: 'arc sine',
	arccos: 'arc cosine',
	arctan: 'arc tangent',
	ln: 'natural log',
	exp: 'e to the',
	dots: 'and so on',
	ldots: 'and so on',
	cdots: 'and so on'
};

/** Commands that only shape the maths and say nothing. */
const SILENT: Record<string, true> = Object.fromEntries(
	[
		...['left', 'right', 'big', 'Big', 'bigg', 'Bigg', 'bigl', 'bigr', 'Bigl', 'Bigr', 'biggl', 'biggr', 'Biggl', 'Biggr', 'limits'],
		...['displaystyle', 'textstyle', 'quad', 'qquad', 'mathbf', 'mathit', 'mathbb', 'mathcal', 'boldsymbol'],
		...[',', ';', ':', '>', '!', ' ', '{', '}']
	].map((c) => [c, true])
);

/** What is taken over a range or toward something, and said with it. */
const OPERATORS: Record<string, string> = { int: 'integral', iint: 'double integral', iiint: 'triple integral', oint: 'loop integral', sum: 'sum', prod: 'product', lim: 'limit' };
const POWERS: Record<string, string> = { '2': 'squared', '3': 'cubed', '-1': 'inverse', T: 'transpose', '*': 'star', '+': 'plus', '-': 'minus', '\\circ': 'degrees', '\\prime': 'prime' };
/** "enth": a voice spells "nth" out. */
const ROOTS: Record<string, string> = { '2': 'square', '3': 'cube', n: 'enth' };
/** The sign on what a limit goes to. */
const SIDES: Record<string, string> = { '+': 'from the right', '-': 'from the left', '\\pm': 'from either side' };
/** A table's own word for `key` (`\constructor` is no word of ours). */
const word = (table: Record<string, string>, key: string) => (Object.hasOwn(table, key) ? table[key] : undefined);

const BAR = /^(?:\\?\||\\[lr]?[vV]ert)$/;
const VECTOR = /\\(?:mathbf|boldsymbol|vec|langle)/;
/** Upright words whole (`\text{for }`), a command, a run of primes, a two-character sign, spaces, or one character. */
const TOKEN = /\\(?:text[a-z]*|mathrm|operatorname)\*?\s*\{[^{}]*\}|\\[a-zA-Z]+|'+|[<>]=|\s+|\\?[^]/g;

/** The words of a part that others follow, with a pause after several terms: "x plus 1, over 2". */
function part(tex: string): string {
	const words = mathWords(tex);
	return / (?:plus|minus|times|over|of|from|to the) /.test(words) ? `${words},` : words;
}

/**
 * One LaTeX expression as words, read once from left to right; what a command takes is read the same way. A comma is
 * a pause: it says where a fraction, a root or a power ends, so `\frac1x+1` ("1 over x, plus 1") is not heard as
 * `\frac1{x+1}` ("1 over x plus 1").
 */
export function mathWords(tex: string): string {
	const t = tex.match(TOKEN) ?? [];
	let i = 0;
	let said = '';
	/** what was just read, spaces and shapes aside */
	let last = '';
	/** in a function given in pieces: what follows `&` is when a piece holds */
	let pieces = false;
	/** a variable goes to what is being read: a sign on that is a side */
	let toward = false;

	const add = (words: string) => {
		said += ` ${words} `;
	};
	const next = () => {
		while (/^\s/.test(t[i] ?? '')) i++;
		return t[i] ?? '';
	};
	/** What a command or a script takes, as written: what its braces hold, or the one symbol after it. */
	const arg = (open = '{', close = '}') => {
		if (next() !== open) return t[i++] ?? '';
		const from = ++i;
		for (let deep = 1; i < t.length; i++) {
			if (t[i] === open) deep++;
			else if (t[i] === close && --deep === 0) return t.slice(from, i++).join('').trim();
		}
		return t.slice(from).join('');
	};
	/** What is written under and over what was just read, in either order. */
	const bounds = () => {
		let under = '';
		let over = '';
		for (let k = next(); k === '_' || k === '^' || k === '\\limits'; k = next()) {
			i++;
			if (k === '_') under = part(arg());
			else if (k === '^') over = part(arg());
		}
		return { under, over };
	};

	while (i < t.length) {
		const s = t[i++];
		const name = s[0] === '\\' ? s.slice(1) : '';
		if (/^\s/.test(s) || Object.hasOwn(SILENT, name)) {
			said += ' ';
			// `\right.` closes with nothing
			if ((name === 'left' || name === 'right') && next() === '.') i++;
			continue;
		}
		const before = last;
		last = s;
		if (BAR.test(s)) {
			if (next() === '_') {
				const { under, over } = bounds();
				add(over ? `from ${under} to ${over}` : `at ${under}`);
				continue;
			}
			let end = i;
			for (let deep = 0; end < t.length && (deep || !BAR.test(t[end])); end++) deep += Number(t[end] === '{') - Number(t[end] === '}');
			if (end === t.length) continue;
			const inside = t.slice(i, end).join('');
			// in `||x| - 1|` the outer bar opens here, and says nothing where it closes
			if (inside) i = end + 1;
			add(`the ${s === '\\|' || VECTOR.test(inside) ? 'magnitude' : 'absolute value'} of ${inside && `${mathWords(inside)},`}`);
			continue;
		}
		switch (s) {
			case '{':
				i--;
				last = arg();
				add(mathWords(last));
				break;
			case '^': {
				const p = arg();
				const known = (toward && word(SIDES, p)) || word(POWERS, p);
				// a number is heard for what it is, unless a factor follows: x^4y is not x^{4y}
				const pause = !/^\d+$/.test(p) || /^[\w\\(]/.test(next()) ? ',' : '';
				add(known ?? `to the ${mathWords(p).replace(/^the /, '')}${pause}`);
				break;
			}
			case '_': {
				const n = part(arg());
				add(/^[a-zA-Z]$/.test(n) && /^[+-]$/.test(next()) ? `sub ${n},` : `sub ${n}`);
				break;
			}
			case '(':
				// a function of what the brackets hold, not a product: f(…), y′(…), f⁻¹(…), or any letter with one symbol in them
				if (/^(?:[fghFGHO]|'+)$/.test(before) || /(?<![a-zA-Z])[fghFGH]\s+inverse\s*$/.test(said) || (/^[a-zA-Z]$/.test(before) && t[i + 1] === ')')) add('of');
				said += s;
				break;
			case ']':
				said += s;
				if (next() === '_') {
					const { under, over } = bounds();
					add(over ? `from ${under} to ${over}` : `sub ${under}`);
				}
				break;
			case '\\frac':
			case '\\dfrac':
			case '\\tfrac':
				add(`${part(arg())} over ${mathWords(arg())},`);
				break;
			case '\\binom':
				add(`${part(arg())} choose ${mathWords(arg())},`);
				break;
			case '\\sqrt': {
				const n = next() === '[' ? arg('[', ']') : '2';
				add(`the ${word(ROOTS, n) ?? `${mathWords(n)}th`} root of ${mathWords(arg())},`);
				break;
			}
			case '\\vec':
				add(`vector ${mathWords(arg())}`);
				break;
			case '\\hat':
			case '\\bar':
				add(`${mathWords(arg())} ${name}`);
				break;
			case '\\log':
				if (next() === '_') {
					i++;
					add(`log base ${part(arg())} of`);
				} else add('log');
				break;
			case '\\to':
			case '\\rightarrow':
				toward = /^[a-z]$/.test(before) || GREEK.includes(before.slice(1));
				add('goes to');
				break;
			case '\\cdot':
			case '\\times': {
				const vectors = /^\s*\(?d?\\(?:mathbf|boldsymbol|vec|langle)/.test(t.slice(i, i + 4).join(''));
				add(!vectors ? 'times' : name === 'cdot' ? 'dot' : 'cross');
				break;
			}
			case '\\begin':
				pieces = arg() === 'cases';
				break;
			case '\\end':
				arg();
				break;
			case '&':
				add(pieces && !next().startsWith('\\text') ? 'when' : '');
				break;
			case '\\\\':
				// `\\[6pt]`: how far down the next line starts
				if (t[i] === '[') arg('[', ']');
				add(';');
				break;
			default: {
				const operator = word(OPERATORS, name);
				const upright = /^\\\w+\*?\s*\{([^]*)\}$/.exec(s);
				if (operator) {
					const { under, over } = bounds();
					add(`the ${operator}${!under ? '' : name === 'lim' ? ` as ${under}` : over ? ` from ${under} to ${over}` : ` over ${under}`} of`);
				} else if (upright) add(upright[1]);
				else if (GREEK.includes(name.toLowerCase())) add(name.toLowerCase().replace(/^var/, ''));
				else if (name) add(word(WORDS, name) ?? name);
				else if (Object.hasOwn(WORDS, s)) add(WORDS[s]);
				// letters side by side are a product or a differential: "d y", not "die"
				else said += /^[a-zA-Z]$/.test(s) && /^[a-zA-Z]$/.test(before) ? ` ${s}` : s;
			}
		}
	}
	return (
		said
			.replace(/\s+/g, ' ')
			.replace(/(?<=[([]) | (?=[)\]])/g, '')
			.replace(/[\s,]*([,;])[\s,]*/g, '$1 ')
			// a bracket, a stop or a relation ends a part by itself
			.replace(/, (?=[)\]])/g, '')
			.replace(/[\s,]+([.:])(?!\d)/g, '$1')
			.replace(/, (?=(?:equals|is|goes to|implies|if and) )/g, ' ')
			.replace(/(?:[\s,;]|\bof)+$/, '')
			.trim()
	);
}

/** A message's Markdown and maths as one plain string to speak. */
export function speakable(md: string): string {
	let s = md
		// code and diagrams are for reading, not for hearing
		.replace(/```[\s\S]*?(```|$)/g, ' ')
		.replace(/\$\$([\s\S]+?)\$\$/g, (_, t: string) => ` ${mathWords(t)}. `)
		.replace(/\\\[([\s\S]+?)\\\]/g, (_, t: string) => ` ${mathWords(t)}. `)
		.replace(/\\\(([\s\S]+?)\\\)/g, (_, t: string) => ` ${mathWords(t)} `)
		.replace(/(^|[^\\$])\$([^\s$](?:[^$\n]*?[^\s\\$])?)\$(?!\d)/g, (_, pre: string, t: string) => `${pre}${mathWords(t)}`)
		// pictures say nothing; links say their words
		.replace(/!\[[^\]]*\]\([^)]*\)/g, ' ')
		.replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')
		.replace(/<[^>]+>/g, ' ')
		.replace(/`([^`]*)`/g, '$1')
		// headings, quotes, list marks and rules at the start of a line
		.replace(/^\s{0,3}(#{1,6}|>+|[-*+]|\d+[.)])\s+/gm, '')
		.replace(/^\s*([-*_]\s*){3,}$/gm, ' ')
		// emphasis and strike marks, table pipes
		.replace(/(\*\*|__|\*|~~)(?=\S)([\s\S]*?\S)\1/g, '$2')
		.replace(/(^|\s)_(\S[^_]*?)_(?=\s|[.,;:!?]|$)/g, '$1$2')
		.replace(/\|/g, ' ')
		.replace(/^\s*:?-{3,}:?\s*$/gm, ' ');
	// a line that ends without a stop still pauses
	s = s
		.split('\n')
		.map((l) => l.trim())
		.filter(Boolean)
		.map((l) => (/[.!?:;,]$/.test(l) ? l : `${l}.`))
		.join(' ');
	return s
		.replace(/\s+([.,;:!?])/g, '$1')
		.replace(/([.!?])\.+/g, '$1')
		.replace(/\s+/g, ' ')
		.trim();
}

/**
 * The words as sentences for Piper, so speech starts after the first one is made rather than the whole message.
 * Short ones ride with the next (each is a Piper run), long ones are cut at commas, and the first is kept short
 * (cut at a comma or space by 120 characters) so the cat starts talking quickly.
 */
export function sentences(words: string): string[] {
	const out: string[] = [];
	let carry = '';
	for (const s of words.split(/(?<=[.!?:;])\s+/)) {
		const t = (carry ? `${carry} ${s}` : s).trim();
		if (!t) continue;
		if (t.length < 40) {
			carry = t;
			continue;
		}
		carry = '';
		if (t.length <= 300) out.push(t);
		else {
			let cut = '';
			for (const piece of t.split(/(?<=,)\s+/)) {
				if (cut && cut.length + piece.length > 300) {
					out.push(cut);
					cut = piece;
				} else cut = cut ? `${cut} ${piece}` : piece;
			}
			if (cut) out.push(cut);
		}
	}
	if (carry) out.push(carry);
	const first = out[0];
	if (first && first.length > 120) {
		const at = Math.max(first.lastIndexOf(', ', 120), first.lastIndexOf(' ', 100));
		if (at > 20) out.splice(0, 1, first.slice(0, at + 1).trim(), first.slice(at + 1).trim());
	}
	return out;
}

