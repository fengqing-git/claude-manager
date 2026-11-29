import { useTranslation } from 'react-i18next';
import type { SharePage } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { formatDay, formatPageBytes, isPast, isSoon } from './pageText';

const WEEK = 7 * 24 * 3_600_000;

/**
 * The words around a page: when its link stops working, whose Claude published it, when it
 * last changed, and how much it holds.
 */
export function usePageMeta() {
  const { t } = useTranslation();
  const format = useFormat();

  const expiry = (page: SharePage, now: number): string => {
    if (page.expiresAt === null) return t('sharePages.page.never');
    if (isPast(page.expiresAt, now)) {
      return t('sharePages.page.expiredOn', {
        date: formatDay(page.expiresAt, now, format.locale),
      });
    }
    if (isSoon(page.expiresAt, now)) {
      return t('sharePages.page.expiresAt', { time: format.clock(page.expiresAt, now) });
    }
    return t('sharePages.page.expiresOn', { date: formatDay(page.expiresAt, now, format.locale) });
  };

  const updated = (page: SharePage, now: number): string => {
    const at = Date.parse(page.updatedAt);
    const time =
      now - at < WEEK ? format.relative(at, now) : formatDay(page.updatedAt, now, format.locale);
    return t('sharePages.page.updated', { time });
  };

  return {
    expiry,
    /** Everything after the link, in the order people look for it. */
    details: (page: SharePage, now: number): string[] => [
      expiry(page, now),
      ...(page.account ? [t('sharePages.page.byAccount', { account: page.account })] : []),
      updated(page, now),
      formatPageBytes(page.bytes, format.locale),
      t('sharePages.page.files', { count: page.files }),
    ],
  };
}
