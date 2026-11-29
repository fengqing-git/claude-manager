import type { TFunction } from 'i18next';
import type { MailboxRenewal } from '@/ipc/types';
import { formatDate } from '@/lib/format';

const PLACEHOLDER = /\{(email|date|days)\}/g;

type Values = Record<'email' | 'date' | 'days', string>;

/**
 * Fills the company's `{email}`, `{date}` and `{days}` in one pass, so a value that itself
 * looks like a placeholder stays as it is. Anything else in braces is left alone.
 */
export function fillPlaceholders(template: string, values: Values): string {
  return template.replace(PLACEHOLDER, (_, name: keyof Values) => values[name]);
}

/** Days left as people count them; never below zero once it has expired. */
export function daysLeft(renewal: MailboxRenewal): number {
  return Math.max(0, renewal.daysLeft);
}

/** The reminder's title and message for one seat: the company's words, or the app's own. */
export function renewalWords(
  renewal: MailboxRenewal,
  t: TFunction,
  locale: string,
): { title: string; body: string } {
  const values: Values = {
    email: renewal.email,
    date: formatDate(renewal.expiresAt, locale),
    days: new Intl.NumberFormat(locale).format(daysLeft(renewal)),
  };
  const title =
    renewal.title ??
    t(renewal.expired ? 'mailboxRenewal.expiredTitle' : 'mailboxRenewal.upcomingTitle');
  const body = renewal.body
    ? fillPlaceholders(renewal.body, values)
    : renewal.expired
      ? t('mailboxRenewal.expiredBody', { email: values.email, date: values.date })
      : t('mailboxRenewal.upcomingBody', {
          email: values.email,
          date: values.date,
          days: daysLeft(renewal),
        });
  return { title: fillPlaceholders(title, values), body };
}
