/**
 * How a map card's dithered fill (a DitherFill ramping up from the card's foot) shows the unit's state: in which of the
 * theme's colours (`ink`) and how dense at its top (`to`). States of one kind are one colour at different strengths,
 * so a card never reads as a hue the theme doesn't have: known and some of it are the accent full and half, a unit
 * being learned a sparser accent than one mastered. A unit you know is as sparse but fills the whole card, so it never
 * reads as one still to learn. Only a fading unit, which wants attention, takes a2.
 */
import type { Familiarity, UnitState, UnitStatus } from '../../api/bindings.ts';

export type Fill = { ink: 'accent' | 'a2'; to: number };

/** a fill at full strength */
const FULL = 0.62;
/** a mastery fill, its height the unit's mastery */
const MASTERY = 0.5;

/** A card's fill while Find what you know runs: what the session thinks you know; none for new or not asked yet. */
export function levelFill(level: Familiarity | null): Fill | null {
	if (level === 'known') return { ink: 'accent', to: FULL };
	if (level === 'partial') return { ink: 'accent', to: FULL / 2 };
	return null;
}

/** A card's mastery fill by the unit's status. */
export function statusFill(s: UnitStatus | undefined): Fill {
	if (s === 'fading') return { ink: 'a2', to: MASTERY };
	return { ink: 'accent', to: s === 'learning' || s === 'known' ? MASTERY / 2 : MASTERY };
}

/** How much of the card its status fill covers, 0–1. */
export function fillHeight(s: Pick<UnitState, 'status' | 'mastery'> | undefined): number {
	return s?.status === 'known' ? 1 : (s?.mastery ?? 0);
}
