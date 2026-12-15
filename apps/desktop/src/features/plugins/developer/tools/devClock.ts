const clocks = new Map<string, Intl.DateTimeFormat>();

/** A time to the millisecond on a 24-hour clock, such as 「15:04:05.123」, for lining things up. */
export function preciseTime(at: string, locale: string): string {
  const date = new Date(at);
  if (Number.isNaN(date.getTime())) return at;
  let clock = clocks.get(locale);
  if (!clock) {
    clock = new Intl.DateTimeFormat(locale, {
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      fractionalSecondDigits: 3,
      hourCycle: 'h23',
    });
    clocks.set(locale, clock);
  }
  return clock.format(date);
}
