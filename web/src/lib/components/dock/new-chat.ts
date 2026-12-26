/**
 * A new chat, before its first message: a draft in the dock (its role and attached units), created on the server only
 * when the learner sends something, so an untouched new chat never runs an agent or lands in All chats. A Tutor
 * teaches one unit or none; a Guide or a Builder takes any number.
 */
import type { ChatRole } from '#lib/api/bindings.ts';

/** `excerpt`: the passage it is about ("Ask tutor" in the notes), shown on top and sent with the first message. */
export type NewChatDraft = { role: ChatRole; unitIds: string[]; excerpt?: string };

/** The roles, in the order the role button lists them. */
export const ROLES: readonly ChatRole[] = ['tutor', 'guide', 'builder'];

/** A draft on the map selection: a Tutor on the one selected unit, else a Guide on all of them; `role` overrides. */
export function draftFor(selected: readonly string[], role: ChatRole = selected.length === 1 ? 'tutor' : 'guide'): NewChatDraft {
	return withRole({ role, unitIds: [...selected] }, role);
}

/** Another role; a Tutor keeps the first unit only. */
export function withRole(d: NewChatDraft, role: ChatRole): NewChatDraft {
	return { ...d, role, unitIds: role === 'tutor' ? d.unitIds.slice(0, 1) : d.unitIds };
}

/** Attaches a unit: a Tutor's one unit is replaced, others gather each unit once. */
export function attach(d: NewChatDraft, unitId: string): NewChatDraft {
	if (d.role === 'tutor') return { ...d, unitIds: [unitId] };
	return d.unitIds.includes(unitId) ? d : { ...d, unitIds: [...d.unitIds, unitId] };
}

export function detach(d: NewChatDraft, unitId: string): NewChatDraft {
	return { ...d, unitIds: d.unitIds.filter((id) => id !== unitId) };
}

/**
 * What picking a role on a chat's role button does: nothing for its own role; in a chat with no messages yet (a draft,
 * or one created empty) the role switches in place; an agent can't change role mid-conversation, so a chat with
 * messages opens a new chat of that role.
 */
export function rolePick(current: ChatRole, picked: ChatRole, empty: boolean): 'same' | 'switch' | 'new' {
	if (picked === current) return 'same';
	return empty ? 'switch' : 'new';
}
