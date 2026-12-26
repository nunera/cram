<script lang="ts">
	import { tick } from 'svelte';
	import ArrowUp from '@lucide/svelte/icons/arrow-up';
	import Square from '@lucide/svelte/icons/square';
	import Plus from '@lucide/svelte/icons/plus';
	import ImagePlus from '@lucide/svelte/icons/image-plus';
	import Mic from '@lucide/svelte/icons/mic';
	import MicOff from '@lucide/svelte/icons/mic-off';
	import X from '@lucide/svelte/icons/x';
	import Loader from '#lib/dx/Loader.svelte';
	import { hueAccent, hueInk } from '#lib/dx/palettes.ts';
	import type { ChatRole as Role } from '#lib/api/bindings.ts';
	import { ROLE_HUE } from '#lib/model.ts';
	import EffortChip from './EffortChip.svelte';
	import ListenView from './ListenView.svelte';
	import { ChatSession } from './chat-session.svelte.ts';
	import type { Compose } from './compose.svelte.ts';
	import { filled, listen, voiceLevel, type ListenEvent, type ListenPhase } from './listen.ts';
	import { MAX_PICTURES, picturesIn } from '#lib/pictures.ts';
	import { Speech } from '#lib/speech/speech.svelte.ts';

	/**
	 * A chat's message box, pinned at the foot of the dock's ChatView, of a new chat (NewChatView) and of the Cat tutor's
	 * stage: Enter sends, Shift Enter breaks the line, Stop while the agent works, the effort chip under it. Pictures
	 * come in by pasting, by dropping them on the chat (the view hands drops to the session) or with the picture button
	 * (the camera on a phone); they wait as thumbnails over the box, each with its ×. `el` is the textarea, for focus.
	 *
	 * The box is a terminal line: a › prompt and, while the cursor sits at the end of what is typed, a blinking block
	 * cursor drawn after the text (browsers' own carets can't be blocks everywhere); elsewhere the usual caret. Send
	 * appears once there is something to send; the + menu holds a picture, dictation and effort. Dictation opens the
	 * full-screen listening view (ListenView) on the one speech engine (`Speech`, as New course hears): Done puts what
	 * it heard after what was already typed, the cursor at the end, ready to edit or send; Cancel discards it. Where
	 * this computer can't hear (whisper.cpp or ffmpeg missing), it says what to install.
	 */
	let { session, el = $bindable(), onsent }: { session: Compose; el?: HTMLTextAreaElement; onsent?: () => void } = $props();

	// each role's own hue on the box's edge and caret; the Cat tutor's box (no role) keeps the chat colour
	const hue = $derived('role' in session ? ROLE_HUE[(session as { role: Role }).role] : null);
	const full = $derived(session.pictures.length + session.preparing >= MAX_PICTURES);
	let picker = $state<HTMLInputElement>();
	/** the + menu: picture, dictation and effort, out of sight until wanted */
	let more = $state(false);

	// ── the block cursor: drawn after the text while the caret is at its end and the box has focus
	let focused = $state(false);
	let atEnd = $state(true);
	let scrolled = $state(0);
	const block = $derived(focused && atEnd && !session.locked);
	function where() {
		if (el) atEnd = el.selectionStart === el.selectionEnd && el.selectionEnd === el.value.length;
	}

	// ── dictation, full screen: the sentences heard since the mic opened go into the box on Done
	let phase = $state<ListenPhase>('idle');
	let said = $state<string[]>([]);
	/** The mic's error or install hint is showing (after a tap, until OK). */
	let noticed = $state(false);
	const speech = new Speech((s) => {
		if (phase === 'listening' || phase === 'transcribing') said.push(s);
	});
	const level = $derived(voiceLevel(speech));

	// another chat, or leaving: the mic stops and late words go nowhere
	$effect(() => {
		session;
		void speech.probe();
		return () => {
			phase = 'idle';
			speech.close();
		};
	});

	async function step(event: ListenEvent) {
		phase = listen(phase, event, speech);
		if (phase === 'cancelled') phase = 'idle';
		if (phase !== 'filled') return;
		session.text = filled(session.text, said, '');
		phase = 'idle';
		await tick();
		el?.focus();
		el?.setSelectionRange(session.text.length, session.text.length);
	}
	// Done pressed: the view waits until the last words are written down
	$effect(() => {
		if (phase !== 'transcribing') return;
		void [speech.listening, speech.preparing, speech.status, speech.arriving];
		void step('settled');
	});

	function mic() {
		if (speech.unavailable) {
			noticed = true;
			return;
		}
		said = [];
		noticed = true;
		speech.start();
		void step('open');
	}
	function done() {
		speech.stop();
		void step('done');
	}
	function cancel() {
		speech.close();
		void step('cancel');
	}

	async function send(e?: SubmitEvent) {
		e?.preventDefault();
		if (await session.send()) onsent?.();
	}

	/** A pasted picture (a screenshot, a copied photo) joins the draft; pasted words paste as usual. */
	function paste(e: ClipboardEvent) {
		const data = e.clipboardData;
		const listed = picturesIn(data?.files);
		// some browsers list a pasted picture only among the items
		const files = listed.length ? listed : picturesIn([...(data?.items ?? [])].flatMap((i) => i.getAsFile() ?? []));
		if (!files.length) return;
		e.preventDefault();
		void session.addPictures(files);
	}

	function picked() {
		if (!picker) return;
		void session.addPictures(picturesIn(picker.files));
		picker.value = '';
		el?.focus();
	}
</script>

{#snippet words(text: string)}
	{#each text.split('`') as part, i (i)}{#if i % 2}<code>{part}</code>{:else}{part}{/if}{/each}
{/snippet}

<form class="compose" class:tinted={hue !== null} style={hue === null ? undefined : `--dx-chat: ${hueAccent(hue)}; --dx-chat-ink: ${hueInk(hue)}`} onsubmit={send}>
	{#if session.sendError}<div class="dx-error" role="alert"><span>Didn’t send: {session.sendError}</span><button type="submit" class="dx-link">Try again</button></div>{/if}
	{#if session.pictureError}<div class="dx-error" role="alert"><span>{session.pictureError}</span><button type="button" class="dx-link" onclick={() => (session.pictureError = null)}>OK</button></div>{/if}
	{#if noticed && phase === 'idle' && speech.error}<div class="note" role="note"><span>{@render words(speech.error)}</span><button type="button" class="dx-link" onclick={() => (noticed = false)}>OK</button></div>{/if}
	{#if session.pictures.length || session.preparing}
		<ul class="pics" aria-label="Pictures to send">
			{#each session.pictures as p, i (p.id)}
				<li class="pic">
					<img src={p.url} alt={`Picture ${i + 1}`} draggable="false" />
					<button type="button" class="drop" aria-label={`Remove picture ${i + 1}`} title="Remove" onclick={() => session.removePicture(p.id)}><X /></button>
				</li>
			{/each}
			{#each { length: session.preparing } as _, i (i)}
				<li class="pic wait"><Loader kind="breathe" size={14} label="Getting the picture ready" /></li>
			{/each}
		</ul>
	{/if}
	<div class="field" class:over={session.dragging}>
		<div class="plus" onfocusout={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) more = false; }}>
			<button type="button" class="dx-icon attach" aria-label="More: picture, dictation, effort" aria-expanded={more} title="Picture, dictation, effort" onclick={() => (more = !more)}><Plus /></button>
			{#if more}
				<div class="menu dx-pane dx-raised" role="menu" aria-label="Picture, dictation, effort">
					<button type="button" role="menuitem" class="item" title={full ? `Up to ${MAX_PICTURES} pictures` : 'Add a picture (or paste one)'} disabled={session.locked || full} onclick={() => { more = false; picker?.click(); }}><ImagePlus size={14} /> Add a picture</button>
					{#if speech.supported}
						<button
							type="button"
							role="menuitem"
							class="item"
							class:off={speech.unavailable}
							title={speech.unavailable ? (speech.error ?? 'Dictation isn’t set up') : 'Dictate: talk, then Done puts the words in the box'}
							disabled={session.locked}
							onclick={() => { more = false; mic(); }}>{#if speech.unavailable}<MicOff size={14} /> Dictation isn’t set up{:else}<Mic size={14} /> Dictate{/if}</button
						>
					{/if}
					{#if !session.agentOff}<EffortChip {session} />{/if}
				</div>
			{/if}
		</div>
		<input bind:this={picker} type="file" accept="image/*" multiple hidden onchange={picked} />
		{#if phase !== 'idle'}
			<span class="wave" aria-label="Listening" style:--lv={level}>{#each { length: 24 } as _, i (i)}<i style:--i={i}></i>{/each}</span>
		{/if}
		<span class="prompt" aria-hidden="true">›</span>
		<span class="type">
			<textarea
				bind:this={el}
				bind:value={session.text}
				class:blocked={block}
				rows="1"
				placeholder={session.agentOff ? 'The agents are off' : session.locked ? 'Answer the question above first' : session.hint}
				aria-label="Message"
				disabled={session.locked}
				onpaste={paste}
				onfocus={() => ((focused = true), where())}
				onblur={() => (focused = false)}
				oninput={where}
				onkeyup={where}
				onclick={where}
				onselect={where}
				onscroll={(e) => (scrolled = e.currentTarget.scrollTop)}
				onkeydown={(e) => {
					if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
						e.preventDefault();
						void send();
					}
				}}
			></textarea>
			{#if block}<span class="mirror" aria-hidden="true"><span style:translate={`0 ${-scrolled}px`}>{session.text}<i class="cursor"></i></span></span>{/if}
		</span>
		{#if session instanceof ChatSession && session.working}
			<button type="button" class="dx-icon" aria-label="Stop the agent" title="Stop" onclick={() => session.stop()}><Square /></button>
		{/if}
		{#if session.text.trim() || session.pictures.length}
			<div class="keys">
				<button type="submit" class="key send" aria-label="Send" title="Send (Enter)" disabled={!session.ready || session.sending || session.locked}><ArrowUp /></button>
			</div>
		{/if}
	</div>
</form>

{#if phase === 'listening' || phase === 'transcribing'}
	<ListenView {speech} {said} {level} {phase} ondone={done} oncancel={cancel} />
{/if}

<style>
	.compose {
		display: grid;
		gap: 6px;
		padding: 10px var(--side, 16px) 16px;
	}
	/* `--inset`: the gap around the keys on the right edge, the same above, beside and below them */
	.field {
		--inset: 3px;
		display: flex;
		align-items: flex-end;
		gap: 4px;
		padding: var(--inset) var(--inset) var(--inset) 5px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: var(--dx-sunk);
		/* the terminal line, lifted a little off the dock as a slight floating card */
		box-shadow: 0 2px 10px -4px color-mix(in oklch, black 45%, transparent);
	}
	.prompt {
		align-self: flex-end;
		padding: 0 2px 11px 6px;
		font: 600 17px/1 var(--dx-mono);
		color: var(--dx-chat);
		user-select: none;
	}
	/* typing changes only the caret: a block in the chat colour, drawn after the text (`.cursor`) where the caret is at
	   the end, and the browser's own caret elsewhere */
	.field textarea {
		caret-color: var(--dx-chat);
		caret-shape: block;
	}
	.field textarea.blocked {
		caret-color: transparent;
	}
	.type {
		position: relative;
		flex: 1;
		align-self: stretch;
		display: flex;
		min-inline-size: 0;
	}
	/* the text again, invisible and laid out exactly like the box's, so the cursor lands right after its last letter */
	.mirror {
		position: absolute;
		inset: 0;
		overflow: hidden;
		padding: 9px 0 9px 2px;
		font: 14px/1.45 var(--dx-mono);
		white-space: pre-wrap;
		overflow-wrap: break-word;
		color: transparent;
		pointer-events: none;
	}
	.mirror > span {
		display: block;
	}
	.cursor {
		display: inline-block;
		inline-size: 0.6em;
		block-size: 1.25em;
		margin-inline-start: 1px;
		vertical-align: text-bottom;
		background: var(--dx-chat);
		animation: blink 1.05s steps(1, end) infinite;
	}
	@keyframes blink {
		50% {
			opacity: 0;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.cursor {
			animation: none;
		}
	}
	.tinted .field {
		border-color: color-mix(in oklch, var(--dx-chat) 45%, transparent);
	}
	.field.over {
		border-color: var(--dx-chat);
	}
	.field.over {
		border-style: dashed;
	}
	.field:has(textarea:disabled) {
		opacity: 0.45;
		border-style: dashed;
	}
	.plus {
		position: relative;
		align-self: flex-end;
	}
	.menu {
		position: absolute;
		inset: auto auto calc(100% + 8px) 0;
		z-index: 5;
		display: grid;
		gap: 2px;
		inline-size: 260px;
		container-type: inline-size;
		padding: 4px;
	}
	.item {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 7px 10px;
		border: 0;
		border-radius: var(--dx-r-sm);
		background: none;
		font: inherit;
		font-size: 13px;
		color: var(--dx-ink);
		text-align: start;
		cursor: pointer;
	}
	.item:hover:not(:disabled) {
		background: var(--dx-line);
	}
	.item:disabled {
		color: var(--dx-ink-3);
		cursor: default;
	}
	.item.off {
		opacity: 0.6;
	}
	/* the mic live: a wave of the voice across the box (the full-screen view shows the words) */
	.wave {
		flex: 1;
		align-self: center;
		display: flex;
		align-items: center;
		gap: 3px;
		block-size: 28px;
	}
	.wave i {
		flex: 1;
		block-size: calc(4px + var(--lv, 0) * 22px * (0.4 + 0.6 * sin(var(--i) * 0.9)));
		min-block-size: 3px;
		background: var(--dx-chat);
		border-radius: 1px;
		transition: block-size 0.1s linear;
	}
	.attach {
		align-self: flex-end;
		margin-block-end: 2px;
		inline-size: 36px;
		block-size: 36px;
	}
	.field textarea {
		flex: 1;
		align-self: stretch;
		min-inline-size: 0;
		min-block-size: 36px;
		max-block-size: 220px;
		field-sizing: content;
		resize: none;
		padding: 9px 0 9px 2px;
		background: none;
		border: 0;
		outline: none;
		font: 14px/1.45 var(--dx-mono);
		color: var(--dx-ink);
	}
	.field textarea::placeholder {
		color: var(--dx-ink-3);
	}
	/* pictures waiting to go: square thumbnails on a hairline, each with its × in the corner */
	.pics {
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.pic {
		position: relative;
		display: grid;
		place-items: center;
		inline-size: 64px;
		block-size: 64px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: var(--dx-sunk);
		overflow: hidden;
	}
	.pic img {
		inline-size: 100%;
		block-size: 100%;
		object-fit: cover;
	}
	.drop {
		position: absolute;
		inset: 2px 2px auto auto;
		display: grid;
		place-items: center;
		inline-size: 20px;
		block-size: 20px;
		padding: 0;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r-sm);
		background: var(--dx-pane-solid);
		color: var(--dx-ink);
		cursor: pointer;
	}
	.drop:hover,
	.drop:focus-visible {
		border-color: var(--dx-chat);
	}
	.drop :global(svg) {
		inline-size: 12px;
		block-size: 12px;
	}
	/* send fills the box's right edge: a quiet rounded key, the box's corner less the inset */
	.keys {
		flex: none;
		align-self: stretch;
		display: grid;
		grid-template-rows: minmax(28px, 1fr);
		grid-auto-rows: 28px;
		gap: var(--inset);
		inline-size: 34px;
	}
	.key {
		display: grid;
		place-items: center;
		padding: 0;
		border: 0;
		border-radius: max(1px, calc(var(--dx-r) - var(--inset)));
		background: var(--dx-line);
		color: var(--dx-ink-2);
		cursor: pointer;
		transition:
			background 0.15s var(--dx-ease),
			color 0.15s var(--dx-ease);
	}
	.key :global(svg) {
		inline-size: 16px;
		block-size: 16px;
	}
	.key:hover:not(:disabled) {
		background: var(--dx-line-2);
		color: var(--dx-ink);
	}
	.key:focus-visible {
		outline: 1px solid var(--dx-chat);
		outline-offset: 0;
	}
	.key:disabled {
		color: var(--dx-ink-3);
		cursor: default;
	}
	/* the arrow drawn heavier than other icons, readable while there is nothing to send too */
	.send :global(svg) {
		stroke-width: 2.6;
	}
	.send:disabled {
		color: var(--dx-ink-2);
	}
	/* the accent only once there is something to send, the arrow in the near-black made for accent fills */
	.send:not(:disabled),
	.send:not(:disabled):hover {
		background: var(--dx-chat);
		color: var(--dx-on-accent);
	}
	.send:not(:disabled):hover {
		background: color-mix(in oklch, var(--dx-chat) 85%, var(--dx-ink));
	}
	/* the mic's word: an error, or what to install */
	.note {
		display: flex;
		align-items: baseline;
		gap: 10px;
		padding: 8px 10px;
		border: 1px solid var(--dx-line-2);
		border-radius: var(--dx-r);
		background: var(--dx-sunk);
		font-size: 12.5px;
		line-height: 1.45;
		color: var(--dx-ink-2);
	}
	.note span {
		flex: 1;
		min-inline-size: 0;
	}
	.note code {
		font-family: var(--dx-mono);
		font-size: 11.5px;
		color: var(--dx-ink);
		overflow-wrap: anywhere;
	}
	@media (pointer: coarse) {
		/* a 44px target for the × on a touch screen, the visible box staying small */
		.drop::after {
			content: '';
			position: absolute;
			inset: -12px;
		}
		.attach {
			inline-size: 44px;
			block-size: 44px;
			margin: -4px 0;
		}
		.keys {
			inline-size: 44px;
			grid-template-rows: minmax(40px, 1fr);
			grid-auto-rows: 40px;
		}
	}
	@media (max-width: 760px) {
		.compose {
			padding-block-end: 10px;
		}
	}
</style>
