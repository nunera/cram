<script lang="ts">
	import Plus from '@lucide/svelte/icons/plus';
	import Zap from '@lucide/svelte/icons/zap';
	import Command from '@lucide/svelte/icons/command';
	import Import from '@lucide/svelte/icons/import';
	import UsersRound from '@lucide/svelte/icons/users-round';
	import BellIcon from '@lucide/svelte/icons/bell';
	import Settings2 from '@lucide/svelte/icons/settings-2';
	import { page } from '$app/state';
	import { dissolve } from '#lib/dx/dither.ts';
	import { dragsFiles, isCram } from '#lib/share.ts';
	import Button from '#lib/dx/Button.svelte';
	import DotField from '#lib/dx/DotField.svelte';
	import Loader from '#lib/dx/Loader.svelte';
	import Logo from '#lib/dx/Logo.svelte';
	import AgentBanner from '#lib/components/AgentBanner.svelte';
	import ConnectFirst from '#lib/components/ai/ConnectFirst.svelte';
	import Courses from '#lib/components/home/Courses.svelte';
	import { byExam } from '#lib/components/home/folders.ts';
	import NewCourse from '#lib/components/NewCourse.svelte';
	import Ask from '#lib/components/home/Ask.svelte';
	import Bell from '#lib/components/bell/Bell.svelte';
	import ProfileOffer from '#lib/components/account/ProfileOffer.svelte';
	import SignIn from '#lib/components/account/SignIn.svelte';
	import Face from '#lib/components/account/Face.svelte';
	import { account } from '#lib/account.svelte.ts';
	import { live } from '#lib/api/events.svelte.ts';
	import { ui } from '#lib/ui.svelte.ts';

	// On a first launch (no courses yet) the sign-in page offers itself once, with "Use without an account" beside
	// Google, until the learner signs in, makes a profile on this computer or goes on without an account (`/?signin`
	// brings it back). A library that already has courses opens straight to Home: signing in waits in the profile
	// until asked for. Right after the first sign-in its "Nice to meet you" step shows. An account that can't be read
	// (an older server, say) never blocks home.
	void account.load();
	live.courses.ensure();
	const gate = $derived.by(() => {
		const a = account.current;
		if (!a) return account.error ? 'home' : 'wait';
		if (account.needsSchool || (!a.signedIn && page.url.searchParams.has('signin'))) return 'signin';
		if (a.signedIn || a.skipped || a.local) return 'home';
		if (live.courses.value === undefined) return live.courses.error ? 'home' : 'wait';
		return live.courses.value.length ? 'home' : 'signin';
	});

	// Then, still with no courses, connecting an AI offers itself once: the tutor needs one, and nothing is in the way of
	// it yet. "Not now" leaves it to the line on Home.
	const LATER = 'cram.connect.later';
	let later = $state(localStorage.getItem(LATER) === '1');
	const connect = $derived.by(() => {
		if (gate !== 'home' || later || live.courses.error) return 'no';
		if (live.courses.value === undefined) return 'wait';
		if (live.courses.value.length || live.agent.error) return 'no';
		if (!live.agent.value) return 'wait';
		return live.agent.value.installed && !live.agent.value.available ? 'yes' : 'no';
	});
	function notNow() {
		later = true;
		localStorage.setItem(LATER, '1');
	}

	// courses by exam (soonest first), then quick crams, newest first
	const courses = $derived([...(live.courses.value ?? [])].sort(byExam));

	// a .cram dropped anywhere on Home opens the import preview; drops a zone already took (sources) are left alone
	let dragging = $state(false);
	let depth = 0;
	const sheetOpen = () => ui.importing !== null || ui.newCourse || ui.quickCram;
	function enter(e: DragEvent) {
		if (!dragsFiles(e) || sheetOpen() || gate !== 'home') return;
		depth++;
		dragging = courses.length > 0;
	}
	function over(e: DragEvent) {
		if (!dragsFiles(e)) return;
		// without this the browser opens the file in place of CRAM
		e.preventDefault();
	}
	function leave(e: DragEvent) {
		if (!dragsFiles(e)) return;
		depth = Math.max(0, depth - 1);
		if (!depth) dragging = false;
	}
	function drop(e: DragEvent) {
		if (!dragsFiles(e)) return;
		depth = 0;
		dragging = false;
		if (e.defaultPrevented || sheetOpen() || gate !== 'home') {
			e.preventDefault();
			return;
		}
		e.preventDefault();
		const files = [...(e.dataTransfer?.files ?? [])];
		const cram = files.find(isCram);
		if (cram) ui.openImport(cram);
		else if (files.length) ui.say(`${files[0].name} isn’t a .cram file. Drop a .cram to add a course someone shared.`);
	}
</script>

<svelte:head><title>CRAM</title></svelte:head>

<svelte:window ondragenter={enter} ondragover={over} ondragleave={leave} ondrop={drop} />

{#if gate === 'wait' || connect === 'wait'}
	<div class="gate" aria-busy="true"><Loader kind="breathe" size={20} label="Opening CRAM" /></div>
{:else if gate === 'signin'}
	<SignIn />
{:else if connect === 'yes'}
	<ConnectFirst ondone={() => ui.say('Connected. Your tutor is on.')} onlater={notNow} />
{:else}
<main class="home">
	<header class="top">
		<h1 class="mark"><Logo size={30} /></h1>
		<span class="grow"></span>
		<Button variant={courses.length ? 'quiet' : 'secondary'} onclick={() => ui.openImport()} title="Add a course someone shared: a .cram file or a link" aria-label="Import a course">
			{#snippet icon()}<Import />{/snippet}
			<span class="wide">Import</span>
		</Button>
		<span class="qbtn">
			<Button variant={courses.length ? 'quiet' : 'secondary'} onclick={() => (ui.quickCram = true)} title="Go over one thing with the tutor, no course to set up; add notes or files if you like">
				{#snippet icon()}<Zap />{/snippet}
				Quick cram
			</Button>
		</span>
		{#if courses.length}
			<Button variant="primary" onclick={() => (ui.newCourse = true)} title="New course" aria-label="New course">
				{#snippet icon()}<Plus />{/snippet}
				<span class="wide">New course</span>
			</Button>
		{/if}
		<button type="button" class="dx-icon cmd" title="Go to or do (Ctrl K)" aria-label="Open the command palette" onclick={() => (ui.palette = true)}><Command /></button>
		<Bell>
			{#snippet trigger({ unread, open, toggle })}
				<button type="button" class="dx-icon bell" aria-haspopup="dialog" aria-expanded={open} aria-pressed={open} title={unread ? `Inbox · ${unread} new` : 'Inbox'} aria-label={unread ? `Inbox, ${unread} new` : 'Inbox'} onclick={toggle}
					><BellIcon />{#if unread}<span class="unread" aria-hidden="true"></span>{/if}</button
				>
			{/snippet}
		</Bell>
		<!-- your face once there is a profile; otherwise a neutral Settings (look and account), never a sign-in prompt -->
		{#if account.current?.signedIn}
			<a href="/friends" class="dx-icon" title="Friends" aria-label="Friends"><UsersRound /></a>
		{/if}
		{#if account.who}
			<a href="/profile" class="me" title={account.who.name} aria-label={`You: ${account.who.name}`}><Face person={account.who} size={32} /></a>
		{:else}
			<a href="/profile" class="dx-icon" title="Settings: look and account" aria-label="Settings: look and account"><Settings2 /></a>
		{/if}
	</header>

	<AgentBanner />
	<ProfileOffer />

	{#if live.courses.value === undefined && !live.courses.error}
		<div class="wait"><Loader kind="breathe" size={20} label="Loading your courses" /><span class="dx-label">Loading your courses</span></div>
	{:else if live.courses.error && !live.courses.value}
		<div class="dx-error" role="alert">
			<span>Couldn’t load your courses: {live.courses.error}</span>
			<button type="button" class="dx-link" onclick={() => live.courses.load()}>Try again</button>
		</div>
	{:else if !courses.length}
		<section class="first">
			<div class="intro">
				<div class="band" aria-hidden="true"><DotField energy={0.2} /></div>
				<h2 class="dx-title">What are you studying for?</h2>
				<p class="dx-soft">
					Drop in the syllabus and the textbook, set the exam date, and CRAM builds a map of units, teaches each one, and only asks about something when you’re about to forget it.
				</p>
				<button type="button" class="quick dx-pane" onclick={() => (ui.quickCram = true)}>
					<span class="zap" aria-hidden="true"><Zap /></span>
					<span class="qt"><span class="qh">Just one thing to go over?</span><span class="dx-faint">Quick cram: say what it is, add notes if you like, and the tutor starts.</span></span>
				</button>
			</div>
			<div class="dx-pane form"><NewCourse embedded /></div>
		</section>
	{:else}
		<Ask {courses} />
		<section class="courses" aria-labelledby="courses-title">
			<h2 id="courses-title" class="dx-label">Your courses</h2>
			<Courses {courses} />
		</section>
	{/if}
</main>
{/if}

{#if dragging}
	<div class="drop" aria-hidden="true" transition:dissolve={{ duration: 140 }}>
		<p class="dx-pane dx-raised">Drop the <code>.cram</code> file to see what’s inside</p>
	</div>
{/if}

<style>
	/* nothing for a moment (the account is usually read in a blink), then a quiet loader */
	.gate {
		display: grid;
		place-items: center;
		min-block-size: 100dvh;
		opacity: 0;
		animation: gate-in 300ms var(--dx-ease) 600ms forwards;
	}
	@keyframes gate-in {
		to {
			opacity: 1;
		}
	}
	.drop {
		position: fixed;
		inset: 0;
		z-index: 55;
		display: grid;
		place-items: center;
		background: color-mix(in oklch, var(--dx-ground) 70%, transparent);
		outline: 1px dashed var(--dx-accent);
		outline-offset: -12px;
		pointer-events: none;
	}
	.drop p {
		padding: 14px 18px;
		font-size: 14px;
	}
	.drop code {
		font-family: var(--dx-mono);
		font-size: 13px;
	}
	.home {
		max-inline-size: 1280px;
		margin-inline: auto;
		padding: 18px 48px 64px;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: 32px;
	}
	.top {
		display: flex;
		align-items: center;
		gap: 10px;
		min-block-size: 48px;
	}
	.mark {
		display: flex;
		margin: 0;
	}
	.me {
		display: inline-grid;
		place-items: center;
		border-radius: var(--dx-r);
		text-decoration: none;
	}
	/* links that look like the icon buttons beside them, not like accent links */
	.top a.dx-icon {
		color: var(--dx-ink-3);
	}
	.top a.dx-icon:hover {
		color: var(--dx-ink);
	}
	.grow {
		flex: 1;
	}
	.wait {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 40px 0;
	}
	.courses {
		display: grid;
		gap: 10px;
		margin-block-start: 28px;
	}
	.courses h2 {
		margin: 0;
	}
	/* the bell's unread mark: one small accent square */
	.bell .unread {
		position: absolute;
		inset-block-start: 6px;
		inset-inline-end: 6px;
		inline-size: 6px;
		block-size: 6px;
		border-radius: 1px;
		background: var(--dx-accent);
		box-shadow: 0 0 0 2px var(--dx-ground);
	}
	.first {
		display: grid;
		grid-template-columns: minmax(0, 0.8fr) minmax(0, 1.2fr);
		gap: 32px;
		align-items: start;
		padding-block-start: 4vh;
	}
	.intro {
		position: relative;
		display: grid;
		gap: 14px;
		padding-block-start: 40px;
	}
	.intro .dx-title {
		font-size: 34px;
	}
	.intro p {
		max-inline-size: 44ch;
		font-size: 15px;
	}
	.band {
		position: absolute;
		inset: -30px -20px auto;
		block-size: 70px;
		pointer-events: none;
	}
	/* the other way in: one thing to go over, straight to the tutor */
	.quick {
		display: flex;
		align-items: center;
		gap: 12px;
		max-inline-size: 44ch;
		margin-block-start: 6px;
		padding: 12px 14px;
		border-radius: var(--dx-r);
		color: var(--dx-ink);
		font: inherit;
		text-align: start;
		cursor: pointer;
		transition: border-color 140ms var(--dx-ease);
	}
	.quick:hover {
		border-color: var(--dx-accent);
	}
	.zap {
		display: grid;
		place-items: center;
		flex: none;
		inline-size: 34px;
		block-size: 34px;
		border-radius: var(--dx-r);
		background: color-mix(in oklch, var(--dx-accent) 22%, transparent);
		color: var(--dx-accent-ink);
	}
	.zap :global(svg) {
		inline-size: 16px;
		block-size: 16px;
	}
	.qt {
		display: grid;
		gap: 2px;
		font-size: 13px;
	}
	.qh {
		font-size: 14.5px;
		font-weight: 600;
	}
	.qbtn {
		display: contents;
	}
	.form {
		padding: 22px;
	}
	@media (max-width: 860px) {
		.first {
			grid-template-columns: 1fr;
			gap: 18px;
			padding-block-start: 0;
		}
		.intro .dx-title {
			font-size: 26px;
		}
	}
	@media (max-width: 760px) {
		.home {
			padding: 10px 16px 48px;
			gap: 22px;
		}
		.form {
			padding: 16px;
		}
	}
	@media (max-width: 480px) {
		.top {
			gap: 6px;
		}
		/* no room on a phone: the palette (a keyboard thing) goes, Import and New course keep only their icons, and
		 * Quick cram goes (the field over the courses starts one) */
		.wide,
		.qbtn,
		.cmd {
			display: none;
		}
	}
</style>
