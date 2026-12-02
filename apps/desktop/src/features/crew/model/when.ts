const WEEK_MS = 6 * 24 * 60 * 60 * 1000;

/**
 * A moment as briefly as a line has room for: 「18:40」 today, 「週一 08:00」 within the week ahead,
 * else the date with it.
 */
export function clockText(at: string | number, now: number, locale: string): string {
  const when = new Date(at);
  const clock = { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } as const;
  if (when.toDateString() === new Date(now).toDateString()) {
    return new Intl.DateTimeFormat(locale, clock).format(when);
  }
  const ahead = when.getTime() - now;
  const day =
    ahead > 0 && ahead < WEEK_MS
      ? ({ weekday: 'short' } as const)
      : ({ month: 'numeric', day: 'numeric' } as const);
  return new Intl.DateTimeFormat(locale, { ...day, ...clock }).format(when);
}
