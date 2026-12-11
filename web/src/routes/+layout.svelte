<script lang="ts">
	import '@fontsource-variable/hanken-grotesk';
	import '@fontsource-variable/geist-mono';
	import '@fontsource/geist-pixel';
	import 'katex/dist/katex.min.css';
	import '#lib/dx/lab.css';
	import { untrack, type Snippet } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import Field from '#lib/dx/Field.svelte';
	import Palette, { type PaletteItem } from '#lib/dx/Palette.svelte';
	import Notice from '#lib/components/Notice.svelte';
	import ReloadBar from '#lib/components/ReloadBar.svelte';
	import Sheet from '#lib/dx/Sheet.svelte';
	import NewCourse from '#lib/components/NewCourse.svelte';
	import QuickCram from '#lib/components/QuickCram.svelte';
	import ImportSheet from '#lib/components/share/ImportSheet.svelte';
	import ShareSheet from '#lib/components/share/ShareSheet.svelte';
	import { cssVars, spinRainbow, theme } from '#lib/dx/theme.svelte.ts';
	import { reducedMotion } from '#lib/dx/dither.ts';
	import { catKey, toggleCat } from '#lib/cat/cat.ts';
	import { demo } from '#lib/api/client.ts';
	import { live } from '#lib/api/events.svelte.ts';
	import { askHowLong, chooseNext, learnWithTutor, newQuiz, resumeStep, reviewUnits, startPriming, withResumeSources } from '#lib/actions.ts';
	import { isOpenCram } from '#lib/crunch.ts';
	import { PRIME_KEY, primable, primeEntry } from '#lib/priming.ts';
	import { STATUS_WORD } from '#lib/model.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import { account } from '#lib/account.svelte.ts';

	let { children }: { children: Snippet } = $props();

	// untracked: the stream's own state changes must never re-run (and so close) this effect
	$effect(() => untrack(() => live.start()));
	$effect(() => {
		live.courses.ensure();
		live.agent.ensure();
	});
	$effect(() => {
		document.documentElement.dataset.motion = theme.motion;
	});
	// the Cat tutor's rainbow turns while it is on; with motion reduced it stays a still rainbow
	$effect(() => {
		void theme.motion;
		if (theme.cat && !reducedMotion()) return spinRainbow();
	});

	const courseId = $derived(page.params.id);
	// with what the palette's Continue reads (actions.ts, withResumeSources)
	const store = $derived(courseId ? withResumeSources(live.course(courseId)) : null);

	const items = $derived.by((): PaletteItem[] => {
		const out: PaletteItem[] = [];
		const g = store?.graph.value;
		if (store && g) {
			const s = store;
			out.push(
				{ id: 'cmd-review', kind: 'command', label: 'Begin review', hint: 'everything due', run: () => reviewUnits(s.id) },
				{ id: 'cmd-next', kind: 'command', label: 'What’s next', hint: 'Begin’s chooser: pick what to learn', keywords: 'roadmap next unit choose learn begin', run: () => void chooseNext(s.id) },
				{ id: 'cmd-quiz', kind: 'command', label: 'New quiz', hint: 'any kind, any scope', run: () => newQuiz(s, 'practice', [...ui.selected]) },
				{ id: 'cmd-chat', kind: 'command', label: 'New chat', hint: 'tutor or guide', run: () => (ui.newChat = { courseId: s.id, unitIds: [...ui.selected], role: 'guide' }) },
				{
					id: 'cmd-teach',
					kind: 'command',
					label: 'Teach me something',
					hint: 'the tutor, on any topic',
					keywords: 'tutor learn topic explain any no unit lesson',
					run: () => (ui.newChat = { courseId: s.id, unitIds: [], role: 'tutor' })
				},
				{ id: 'cmd-plan', kind: 'command', label: 'Open the plan', run: () => void goto(`/c/${s.id}/plan`) },
				{ id: 'cmd-sheet', kind: 'command', label: 'Open the cram sheet', hint: 'formulas, methods, your misses', keywords: 'cheat sheet summary print', run: () => void goto(`/c/${s.id}/sheet`) },
				{
					id: 'cmd-cram',
					kind: 'command',
					label: isOpenCram(s.cram.value) ? 'Back to the session' : 'Study now',
					hint: isOpenCram(s.cram.value) ? 'the cram session' : 'pick how long you have',
					keywords: 'cram session begin how long timer',
					run: () => (isOpenCram(s.cram.value) ? void goto(`/c/${s.id}/cram`) : void askHowLong(s.id))
				},
				{ id: 'cmd-insights', kind: 'command', label: 'Open insights', run: () => void goto(`/c/${s.id}/insights`) },
				{ id: 'cmd-share', kind: 'command', label: 'Share this course', hint: 'a .cram file or a link', run: () => (ui.share = s.id) }
			);
			if (g.units.length && primable(g.course))
				out.splice(1, 0, {
					id: 'cmd-prime',
					kind: 'command',
					...primeEntry(g.course.priming, s.priming.value),
					keys: PRIME_KEY,
					keywords: 'find what you know check what i still know priming placement diagnostic already',
					run: () => void startPriming(s)
				});
			// the play button's Continue: back to what the learner was last on, while it is unfinished
			const resume = resumeStep(s);
			if (resume)
				out.unshift({
					id: 'cmd-continue',
					kind: 'command',
					label: `Continue · ${resume.label}`,
					hint: resume.detail,
					keywords: 'continue resume back where i left off last play',
					run: resume.run
				});
			for (const u of g.units) {
				const st = g.states.find((x) => x.unitId === u.id);
				out.push({ id: `u-${u.id}`, kind: 'unit', label: u.title, hint: st ? STATUS_WORD[st.status] : u.module, run: () => void goto(`/c/${s.id}?unit=${u.id}`) });
				out.push({ id: `l-${u.id}`, kind: 'command', label: `Learn ${u.title} with the tutor`, run: () => void learnWithTutor(s, u.id) });
			}
		}
		for (const c of live.courses.value ?? []) if (c.id !== courseId) out.push({ id: `c-${c.id}`, kind: 'course', label: `Switch to ${c.title}`, hint: c.subject, run: () => void goto(`/c/${c.id}`) });
		out.push(
			{ id: 'cmd-new-course', kind: 'command', label: 'New course', run: () => (ui.newCourse = true) },
			{ id: 'cmd-quick-cram', kind: 'command', label: 'Quick cram', hint: 'go over one thing with the tutor', keywords: 'quick fast tutor topic one thing', run: () => (ui.quickCram = true) },
			{ id: 'cmd-import', kind: 'command', label: 'Import a course', hint: 'a .cram file or a share link', run: () => ui.openImport() },
			{
				id: 'cmd-colours',
				kind: 'command',
				label: 'Change colours',
				hint: 'main colour and chat colour',
				keywords: 'theme look color colour accent palette purple appearance chat bubble',
				run: () => void goto('/profile#look')
			},
			...(theme.catFound
				? [
						{
							id: 'cmd-cat',
							kind: 'command' as const,
							label: `Cat tutor: ${theme.cat ? 'on' : 'off'}`,
							hint: theme.cat ? 'turn it off' : 'turn it on',
							keywords: 'cat meow rainbow easter egg tutor whiteboard',
							run: () => toggleCat()
						}
					]
				: []),
			{
				id: 'cmd-account',
				kind: 'command',
				label: account.current?.signedIn ? 'Account: go offline' : 'Account: sign in',
				hint: account.current?.signedIn ? 'sign this computer out, keep everything here' : 'optional: friends and sending courses',
				keywords: 'account sign in log in login google offline sign out logout profile',
				run: () => void goto('/profile#account')
			},
			{ id: 'cmd-home', kind: 'command', label: 'All courses', run: () => void goto('/') }
		);
		if (account.current?.signedIn) out.push({ id: 'cmd-friends', kind: 'command', label: 'Friends', hint: 'invites, requests, profiles', keywords: 'friends invite people', run: () => void goto('/friends') });
		return out;
	});

	function key(e: KeyboardEvent) {
		if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
			e.preventDefault();
			ui.palette = !ui.palette;
		}
		catKey(e);
	}
</script>

<svelte:window onkeydown={key} />

<div class="dx root" style={cssVars()}>
	<Field />
	<div class="app">{@render children()}</div>
	{#if demo}<p class="demo dx-label" title="Showing built-in demo data, not your courses. Remove ?fixture=1 (or open with ?fixture=0) to use the real server.">Demo data</p>{/if}
	{#if theme.cat}<div class="rainbow" aria-hidden="true"></div>{/if}
	{#if ui.palette}<Palette {items} onclose={() => (ui.palette = false)} />{/if}
	<Notice />
	<ReloadBar />
	{#if ui.newCourse}
		<Sheet title="New course" about="One question at a time." onclose={() => (ui.newCourse = false)} width={720}>
			<NewCourse onclose={() => (ui.newCourse = false)} />
		</Sheet>
	{/if}
	{#if ui.quickCram}<QuickCram />{/if}
	{#if ui.importing}<ImportSheet />{/if}
	{#if ui.share && live.course(ui.share).graph.value}<ShareSheet store={live.course(ui.share)} />{/if}
</div>

<style>
	.root {
		position: relative;
		min-block-size: 100dvh;
		background: var(--dx-ground);
	}
	.app {
		position: relative;
		z-index: 1;
		min-block-size: 100dvh;
	}
	/* the Cat tutor is on: a still rainbow along the top edge, in the dither's steps */
	.rainbow {
		position: fixed;
		z-index: 96;
		inset-block-start: 0;
		inset-inline: 0;
		block-size: 3px;
		pointer-events: none;
		background: linear-gradient(
			to right in oklch longer hue,
			oklch(0.75 0.15 30),
			oklch(0.75 0.15 29)
		);
		mask: repeating-linear-gradient(to right, #000 0 6px, transparent 6px 8px);
	}
	.demo {
		position: fixed;
		z-index: 90;
		inset-block-end: 8px;
		inset-inline-start: 50%;
		translate: -50% 0;
		padding: 2px 8px;
		border: 1px dashed var(--dx-a2);
		color: var(--dx-a2);
		background: var(--dx-ground);
		pointer-events: auto;
	}
	@media (max-width: 760px) {
		.demo {
			inset-block-end: calc(60px + env(safe-area-inset-bottom));
			opacity: 0.85;
		}
	}
</style>
