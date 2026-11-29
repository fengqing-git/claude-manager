import type { SharePage, SharePageUsage } from '@/ipc/types';

const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const BINARY = 1024;

/** What a visitor of the link meets, as the row's chip says it; `null` when it just works. */
export type PageState = 'locked' | 'disabled' | 'expired' | null;

export function pageState(page: SharePage, now: number): PageState {
  if (page.locked) return 'locked';
  if (!page.enabled || page.status === 'disabled') return 'disabled';
  if (page.status === 'expired' || isPast(page.expiresAt, now)) return 'expired';
  return null;
}

export function isPast(timestamp: string | null, now: number): boolean {
  return timestamp !== null && Date.parse(timestamp) <= now;
}

/** The server's status after a change made here, before its answer says it. */
export function statusAfter(
  page: Pick<SharePage, 'enabled' | 'expiresAt'>,
  now: number,
): SharePage['status'] {
  if (!page.enabled) return 'disabled';
  return isPast(page.expiresAt, now) ? 'expired' : 'active';
}

/** The link as people read it: `cmc.moe/k3v9q2m7x1ab`, without the scheme. */
export function displayLink(url: string): string {
  return url.replace(/^https?:\/\//i, '').replace(/\/$/, '');
}

/** The link when it is a web address the browser may open; anything else stays text. */
export function openableLink(url: string): string | null {
  try {
    const parsed = new URL(url);
    return parsed.protocol === 'https:' || parsed.protocol === 'http:' ? parsed.href : null;
  } catch {
    return null;
  }
}

/**
 * Sizes as the server counts the allowance, in binary units, so the default 50 MiB reads
 * 「50 MB」 rather than 「52.4 MB」.
 */
export function formatPageBytes(bytes: number, locale: string): string {
  const units = ['byte', 'kilobyte', 'megabyte', 'gigabyte'] as const;
  let value = Math.max(0, bytes);
  let index = 0;
  while (value >= BINARY && index < units.length - 1) {
    value /= BINARY;
    index += 1;
  }
  return new Intl.NumberFormat(locale, {
    style: 'unit',
    unit: units[index],
    unitDisplay: 'short',
    maximumFractionDigits: value >= 100 || index === 0 ? 0 : 1,
  }).format(value);
}

/** A calendar day, such as 「11月27日」; another year's with its year. */
export function formatDay(timestamp: string | number, now: number, locale: string): string {
  const at = new Date(timestamp);
  const sameYear = at.getFullYear() === new Date(now).getFullYear();
  return new Intl.DateTimeFormat(locale, {
    ...(sameYear ? {} : { year: 'numeric' }),
    month: 'short',
    day: 'numeric',
  }).format(at);
}

/** Within two days the hour matters too: 「明天下午 3:00」 reads better as a time than a day. */
export function isSoon(timestamp: string, now: number): boolean {
  const left = Date.parse(timestamp) - now;
  return left > 0 && left < 2 * DAY;
}

/** The choices of the expiry menu, counted from the moment one is picked. */
export const EXPIRY_CHOICES = [
  { id: 'never', hours: null },
  { id: 'day', hours: 24 },
  { id: 'week', hours: 7 * 24 },
  { id: 'month', hours: 30 * 24 },
] as const;

export type ExpiryChoice = (typeof EXPIRY_CHOICES)[number]['id'];

export function expiryFrom(choice: ExpiryChoice, now: number): string | null {
  const hours = EXPIRY_CHOICES.find((entry) => entry.id === choice)?.hours ?? null;
  return hours === null ? null : new Date(now + hours * HOUR).toISOString();
}

/** How close the allowance is to its end: a quiet bar, a warning tint, or full. */
export type UsageLevel = 'normal' | 'near' | 'full';

const NEAR = 0.8;

export function bytesLevel(usage: SharePageUsage): UsageLevel {
  if (usage.quotaBytes <= 0 || usage.bytes >= usage.quotaBytes) return 'full';
  return usage.bytes / usage.quotaBytes >= NEAR ? 'near' : 'normal';
}

export function pagesLevel(usage: SharePageUsage): UsageLevel {
  if (usage.maxPages <= 0 || usage.pages >= usage.maxPages) return 'full';
  return usage.pages / usage.maxPages >= 0.9 ? 'near' : 'normal';
}

/** Newest change first, as the server sends them; kept here too so nothing reorders by surprise. */
export function newestFirst(pages: readonly SharePage[]): SharePage[] {
  return [...pages].sort((a, b) => Date.parse(b.updatedAt) - Date.parse(a.updatedAt));
}
