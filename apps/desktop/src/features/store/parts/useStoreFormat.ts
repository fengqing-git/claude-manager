import { useMemo } from 'react';
import { formatBytes, formatNumber, spacedCjk } from '@/lib/format';
import { useFormat } from '@/lib/useFormat';

/** Install counts the way people say them: 「9,830」, then 「7.4 萬」 / "74K". */
export function formatCount(value: number, locale: string): string {
  if (value < 10_000) return formatNumber(value, locale);
  const compact = new Intl.NumberFormat(locale, {
    notation: 'compact',
    maximumFractionDigits: 1,
  }).format(value);
  return spacedCjk(compact, locale);
}

export interface SplitValue {
  value: string;
  unit: string;
}

/** A count as a figure and its unit, for a large figure with a small 「萬」 / "K" beside it. */
export function countParts(value: number, locale: string): SplitValue {
  if (value < 10_000) return { value: formatNumber(value, locale), unit: '' };
  const parts = new Intl.NumberFormat(locale, {
    notation: 'compact',
    maximumFractionDigits: 1,
  }).formatToParts(value);
  return {
    value: parts
      .filter((part) => part.type !== 'compact' && part.type !== 'literal')
      .map((part) => part.value)
      .join(''),
    unit: parts
      .filter((part) => part.type === 'compact')
      .map((part) => part.value)
      .join(''),
  };
}

/** 「2.1 MB」 as 「2.1」 over 「MB」. */
export function sizeParts(bytes: number, locale: string): SplitValue {
  const text = formatBytes(bytes, locale);
  const match = /^([\d.,\s]*\d)\s*(.+)$/u.exec(text);
  return match ? { value: match[1] ?? text, unit: match[2] ?? '' } : { value: text, unit: '' };
}

/** An average of up to five stars with one decimal: 「4.6」. */
export function formatAverage(value: number, locale: string): string {
  return new Intl.NumberFormat(locale, {
    minimumFractionDigits: 1,
    maximumFractionDigits: 1,
  }).format(value);
}

export function useStoreFormat() {
  const format = useFormat();
  const { locale } = format;
  return useMemo(
    () => ({
      ...format,
      count: (value: number) => formatCount(value, locale),
      average: (value: number) => formatAverage(value, locale),
      countParts: (value: number) => countParts(value, locale),
      sizeParts: (bytes: number) => sizeParts(bytes, locale),
      /** 「12月2日」 this year, with the year otherwise. */
      day: (timestamp: string) => {
        const date = new Date(timestamp);
        const isThisYear = date.getFullYear() === new Date().getFullYear();
        const text = new Intl.DateTimeFormat(locale, {
          ...(isThisYear ? {} : { year: 'numeric' }),
          month: 'short',
          day: 'numeric',
        }).format(date);
        return spacedCjk(text, locale);
      },
      date: (timestamp: string) =>
        spacedCjk(
          new Intl.DateTimeFormat(locale, {
            year: 'numeric',
            month: 'short',
            day: 'numeric',
          }).format(new Date(timestamp)),
          locale,
        ),
    }),
    [format, locale],
  );
}
