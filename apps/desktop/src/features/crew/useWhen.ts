import type { TFunction } from 'i18next';
import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import { clockText } from './model/when';

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

function lengthOf(passed: number, as: 'short' | 'span', t: TFunction): string {
  if (!(passed >= MINUTE)) return t(`crew.when.${as}.now`);
  if (passed < HOUR) return t(`crew.when.${as}.minutes`, { count: Math.floor(passed / MINUTE) });
  if (passed < DAY) return t(`crew.when.${as}.hours`, { count: Math.floor(passed / HOUR) });
  return t(`crew.when.${as}.days`, { count: Math.floor(passed / DAY) });
}

/** The times the 協作 page says. */
export function useWhen() {
  const { t } = useTranslation();
  const format = useFormat();
  return useMemo(
    () => ({
      /** 「14:32」 today, else the day and time. */
      clock: (at: string | number) => clockText(at, Date.now(), format.locale),
      /** For a list's edge: 「剛剛」, 「8 分鐘前」, 「3 小時前」, 「昨天」, then the date. */
      ago(at: string | number, now: number): string {
        const when = new Date(at);
        const passed = now - when.getTime();
        if (passed < MINUTE) return t('crew.when.now');
        if (passed < HOUR) return t('crew.when.minutes', { count: Math.floor(passed / MINUTE) });
        if (when.toDateString() === new Date(now).toDateString()) {
          return t('crew.when.hours', { count: Math.floor(passed / HOUR) });
        }
        if (when.toDateString() === new Date(now - DAY).toDateString()) {
          return new Intl.RelativeTimeFormat(format.locale, { numeric: 'auto' }).format(-1, 'day');
        }
        return new Intl.DateTimeFormat(format.locale, { month: 'numeric', day: 'numeric' }).format(
          when,
        );
      },
      /** How long since, for a list's edge: 「22 分」; `span` says it in full. */
      short: (at: string, now: number) => lengthOf(now - Date.parse(at), 'short', t),
      span: (at: string, now: number) => lengthOf(now - Date.parse(at), 'span', t),
      /** How long until, in full: 「25 分鐘」. */
      until: (at: string, now: number) => lengthOf(Date.parse(at) - now, 'span', t),
    }),
    [t, format],
  );
}
