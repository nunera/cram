// Design labs (galleries of option mock-ups to pick a design from) are throwaway. Kept under web/src they were built
// into the app's bundle, fonts and all, and grew to 470 files. Fail `pnpm check` when a folder there is named like one.
import { globSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const LAB = /^(design-?labs?|labs)$/i;

const found = new Set();
for (const entry of globSync('src/**/*', { cwd: root, withFileTypes: true })) {
	if (entry.isDirectory()) continue;
	const folders = entry.parentPath.slice(root.length).split(/[\\/]/);
	const at = folders.findIndex((f) => LAB.test(f));
	if (at >= 0) found.add(folders.slice(0, at + 1).join('/'));
}
if (found.size) {
	console.error(
		`check-no-labs: ${found.size} design lab folder(s) in the app's source. Labs are throwaway mock-ups of options to pick from; in the repo they were built into the app's bundle with their fonts and grew to 470 files. Keep the lab outside the repo and commit only what was picked:\n  ${[...found].sort().join('\n  ')}`
	);
	process.exit(1);
}
