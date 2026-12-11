/**
 * Is a newer CRAM running under this tab? An open tab keeps running the code it loaded with, even after `cram` is
 * rebuilt and restarted, so new features look missing until a reload. The server answers its web build's id
 * (`GET /api/version`, a hash of the embedded build); the tab remembers the id it booted with and asks again on window
 * focus, every minute while the event stream is up, and when the stream comes back after a gap (events.svelte.ts). A
 * different id shows the reload bar (ReloadBar.svelte). Never with the dev server, which serves fresh modules, or the
 * demo data.
 */
import type { BuildInfo } from './api/bindings.ts';
import { demo } from './api/client.ts';

/** How often an open tab asks. */
const EVERY = 60_000;

class Build {
	/** The running server's build when it isn't the one this tab loaded, until dismissed. */
	newer = $state<string | null>(null);
	/** The event stream is open; while it is down the server is restarting, and asking would only fail. */
	up = true;
	#loaded: string | null = null;
	#dismissed: string | null = null;
	#asking = false;

	/** Learns the build this tab runs, then keeps asking; returns a function that stops. */
	start(): () => void {
		if (import.meta.env.DEV || demo) return () => {};
		void this.check();
		const ask = () => {
			if (this.up) void this.check();
		};
		window.addEventListener('focus', ask);
		const timer = window.setInterval(ask, EVERY);
		return () => {
			window.removeEventListener('focus', ask);
			clearInterval(timer);
		};
	}

	/** Asks once. Quiet when the server can't answer (restarting, or a CRAM without the route): the next ask retries. */
	async check(): Promise<void> {
		if (import.meta.env.DEV || demo || this.#asking) return;
		this.#asking = true;
		try {
			const res = await fetch('/api/version', { cache: 'no-store' });
			if (!res.ok) return;
			const { build } = (await res.json()) as BuildInfo;
			if (typeof build !== 'string' || !build) return;
			if (this.#loaded === null) this.#loaded = build;
			else this.newer = build !== this.#loaded && build !== this.#dismissed ? build : null;
		} catch {
			// not reachable right now
		} finally {
			this.#asking = false;
		}
	}

	/** Hides the bar until the server runs yet another build. */
	dismiss(): void {
		this.#dismissed = this.newer;
		this.newer = null;
	}
}

export const build = new Build();
