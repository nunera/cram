/**
 * Words for numbers and times. Every date is local time through Intl; countdowns are in words first ("in 11
 * days"), numbers only where they help a decision.
 */

export const MIN = 60_000;
export const HOUR = 60 * MIN;
export const DAY = 24 * HOUR;

/** Local calendar day of an instant, `YYYY-MM-DD`. */
export function dayKey(ms: number): string {
	const d = new Date(ms);
	return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

/** Local midnight of a `YYYY-MM-DD` day. */
export function dayStart(day: string): number {
	const [y, m, d] = day.split('-').map(Number);
	return new Date(y, (m ?? 1) - 1, d ?? 1).getTime();
}

export function startOfToday(now = Date.now()): number {
	const d = new Date(now);
	return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
}

/** Whole local days from today to the day of `ms` (0 = today, 1 = tomorrow, negative = past). */
export function daysUntil(ms: number, now = Date.now()): number {
	return Math.round((startOfToday(ms) - startOfToday(now)) / DAY);
}

export const WEEKDAYS_LONG = ['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'] as const;

const dateFmt = new Intl.DateTimeFormat(undefined, { weekday: 'short', month: 'short', day: 'numeric' });
const dateTimeFmt = new Intl.DateTimeFormat(undefined, { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
const timeFmt = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' });
const shortFmt = new Intl.DateTimeFormat(undefined, { month: 'short', day: 'numeric' });
const weekdayFmt = new Intl.DateTimeFormat(undefined, { weekday: 'short' });
const rel = new Intl.RelativeTimeFormat(undefined, { numeric: 'auto' });

export const date = (ms: number) => dateFmt.format(ms);
export const dateTime = (ms: number) => dateTimeFmt.format(ms);
export const time = (ms: number) => timeFmt.format(ms);
export const shortDate = (ms: number) => shortFmt.format(ms);
export const weekday = (ms: number) => weekdayFmt.format(ms);

/** "today", "tomorrow", "in 11 days", "3 days ago". */
export function inDays(ms: number, now = Date.now()): string {
	return rel.format(daysUntil(ms, now), 'day');
}

/** The exam countdown: words and the plain day count. */
export function countdown(examAt: number | null, now = Date.now()): { words: string; days: number | null } {
	if (examAt === null) return { words: 'No exam date, just keeping it fresh', days: null };
	const days = daysUntil(examAt, now);
	if (days < 0) return { words: `Was ${date(examAt)}`, days };
	if (days === 0) return { words: `Today at ${time(examAt)}`, days };
	if (days === 1) return { words: `Tomorrow at ${time(examAt)}`, days };
	return { words: `${date(examAt)} · ${days} days`, days };
}

/** "in 10 minutes", "in 3 days", "in 2 months": for when a card comes back. */
export function until(ms: number, now = Date.now()): string {
	const d = ms - now;
	const a = Math.abs(d);
	if (a < MIN) return 'in under a minute';
	if (a < HOUR) return rel.format(Math.round(d / MIN), 'minute');
	if (a < DAY) return rel.format(Math.round(d / HOUR), 'hour');
	if (a < 30 * DAY) return rel.format(Math.round(d / DAY), 'day');
	if (a < 365 * DAY) return rel.format(Math.round(d / (30 * DAY)), 'month');
	return rel.format(Math.round(d / (365 * DAY)), 'year');
}

/** "just now", "5 minutes ago", "3 days ago": for when something happened. */
export function ago(ms: number, now = Date.now()): string {
	return now - ms < MIN ? 'just now' : until(ms, now);
}

/** "45 min", "1 h 20 min". */
export function minutes(n: number): string {
	if (n < 60) return `${Math.round(n)} min`;
	const h = Math.floor(n / 60);
	const m = Math.round(n % 60);
	return m ? `${h} h ${m} min` : `${h} h`;
}

export function pct(x: number): string {
	return `${Math.round(x * 100)}%`;
}

/** A chapter's name without the textbook sections it came from: `3. Derivatives (§2.7-3.6)` → `3. Derivatives`. */
export function chapterTitle(title: string): string {
	return title.replace(/\s*\(§[^)]*\)\s*$/, '').trim() || title.trim();
}

export function bytes(n: number): string {
	if (n < 1024) return `${n} B`;
	if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`;
	return `${(n / 1024 / 1024).toFixed(1)} MB`;
}

/** `YYYY-MM-DD` and `HH:MM` for date/time inputs, local. */
export function toDateInput(ms: number): string {
	return dayKey(ms);
}
export function toTimeInput(ms: number): string {
	const d = new Date(ms);
	return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}
export function fromInputs(day: string, hm: string): number {
	const [h, m] = (hm || '09:00').split(':').map(Number);
	return dayStart(day) + (h ?? 9) * HOUR + (m ?? 0) * MIN;
}
