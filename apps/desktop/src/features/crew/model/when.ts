const WEEK_MS = 6 * 24 * 60 * 60 * 1000;

/**
 * A moment as briefly as a line has room for: 「18:40」 today, 「週一 08:00」 within the week ahead,
 * else the date with it.
 */
export function clockText(at: string | number, now: number, locale: string): string {
  const when = new Date(at);
  const write = (options: Intl.DateTimeFormatOptions) =>
    new Intl.DateTimeFormat(locale, options).format(when);
  const clock = { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' } as const;
  if (when.toDateString() === new Date(now).toDateString()) return write(clock);
  const ahead = when.getTime() - now;
  if (ahead <= 0 || ahead >= WEEK_MS) return write({ month: 'numeric', day: 'numeric', ...clock });
  // Asked for both at once, Japanese puts the day last and Simplified Chinese no space between.
  // Japanese's own short form is a single letter, 「木」: 「木曜」 reads by itself.
  const weekday = locale.startsWith('ja')
    ? write({ weekday: 'long' }).replace(/日$/, '')
    : write({ weekday: 'short' });
  return `${weekday} ${write(clock)}`;
}
