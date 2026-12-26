<script lang="ts">
	import type { CourseStore } from '#lib/api/events.svelte.ts';
	import type { ChatRole } from '#lib/api/bindings.ts';
	import { ui } from '#lib/ui.svelte.ts';
	import Attached from './Attached.svelte';
	import Composer from './Composer.svelte';
	import Passage from './Passage.svelte';
	import RoleButton from './RoleButton.svelte';
	import { NewChatSession } from './new-chat-session.svelte.ts';
	import { withRole, type NewChatDraft } from './new-chat.ts';
	import { ROLE_LABEL } from '#lib/model.ts';
	import { NEW_TAB } from '#lib/dock.svelte.ts';

	/**
	 * A new chat in its dock tab, before its first message: the role button and the attached units on top (both
	 * change the draft), the passage it is about under them if it has one, the message box at the foot with the cursor
	 * in it. Sending creates the chat.
	 */
	let { store, draft }: { store: CourseStore; draft: NewChatDraft } = $props();

	const session = new NewChatSession(
		() => store,
		() => draft
	);
	let composer = $state<HTMLTextAreaElement>();

	$effect(() => {
		if (ui.dock.focusTab !== NEW_TAB || !composer) return;
		composer.focus();
		ui.dock.focusTab = null;
	});

	const set = (d: NewChatDraft) => ui.dock.setDraft(store.id, d);
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<section class="chat" aria-label="New chat" ondragover={(e) => session.dragOver(e)} ondragleave={(e) => session.dragLeave(e)} ondrop={(e) => session.drop(e)}>
	<div class="log">
		<header class="head">
			<p class="meta">
				<RoleButton role={draft.role} empty onpick={(r: ChatRole) => set(withRole(draft, r))} />
				<Attached {store} role={draft.role} unitIds={draft.unitIds} onchange={(unitIds) => set({ ...draft, unitIds })} />
			</p>
			{#if draft.excerpt}<Passage text={draft.excerpt} />{/if}
		</header>
		<p class="sky" aria-hidden="true">{ROLE_LABEL[draft.role]}</p>
	</div>
	<Composer {session} bind:el={composer} />
</section>

<style>
	.chat {
		--col: 1180px;
		--side: max(16px, calc((100% - var(--col)) / 2));
		display: grid;
		grid-template-rows: minmax(0, 1fr) auto;
		grid-template-columns: minmax(0, 1fr);
		min-block-size: 0;
		block-size: 100%;
	}
	/* an empty chat is just the sky: the role's name, faint, in the middle */
	.log {
		display: grid;
		grid-template-rows: auto 1fr;
		overflow: auto;
		padding: 28px var(--side) 12px;
	}
	.head {
		display: grid;
		gap: 8px;
	}
	.meta {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 6px 12px;
		margin: 0;
	}
	.sky {
		align-self: center;
		justify-self: center;
		margin: 0;
		font: 600 28px var(--dx-mono);
		letter-spacing: 0.08em;
		color: var(--dx-ink-3);
		opacity: 0.35;
		user-select: none;
	}
</style>
