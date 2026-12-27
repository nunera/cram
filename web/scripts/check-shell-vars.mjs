// The course shell holds every element of a course page. A CSS variable is inherited, so one that is written on it while
// something moves makes the browser work out the style of all of them again at every step: the dock's edge took 45-190 ms a
// step that way, 6-10 pictures a second. Fail `pnpm check` on a variable set on `.shell`: set it on the element that uses
// it, registered with `@property … inherits: false`.
import { readFileSync } from 'node:fs';

const at = 'src/routes/c/[id]/(shell)/+layout.svelte';
const src = readFileSync(new URL(`../${at}`, import.meta.url), 'utf8');
const shell = /<div\s+class="shell"[^]*?\n>/.exec(src)?.[0];
if (!shell) {
	console.error(`check-shell-vars: no <div class="shell" …> in ${at}. Point this check at the element that holds the course page now.`);
	process.exit(1);
}
const vars = [...shell.matchAll(/style:(--[\w-]+)/g)].map((m) => m[1]);
if (vars.length) {
	console.error(`check-shell-vars: ${vars.join(', ')} set on .shell in ${at}. Every element of the page inherits it, so each change restyles them all (45-190 ms a step of a drag). Set it on the element that uses it, registered with @property and inherits: false.`);
	process.exit(1);
}
