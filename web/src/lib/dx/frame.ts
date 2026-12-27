/**
 * `run` once a picture, with the newest values it was called with. For what follows the pointer: a mouse moves several
 * times a frame (WebKit hands a page every move, and lays the page out to say what is under each), and only the last of
 * them can be seen. Letting go, `flush` runs a move still waiting at once; `stop` forgets it.
 */
export function perFrame<A extends unknown[]>(run: (...given: A) => void, ask: (step: () => void) => number = requestAnimationFrame, drop: (id: number) => void = cancelAnimationFrame) {
	let waiting = 0;
	let newest: A;
	const step = () => {
		waiting = 0;
		run(...newest);
	};
	const stop = () => {
		drop(waiting);
		waiting = 0;
	};
	const flush = () => {
		if (!waiting) return;
		drop(waiting);
		step();
	};
	const follow = (...given: A) => {
		newest = given;
		waiting ||= ask(step);
	};
	return Object.assign(follow, { flush, stop });
}
