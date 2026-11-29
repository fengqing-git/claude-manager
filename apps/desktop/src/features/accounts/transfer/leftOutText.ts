import type { TFunction } from 'i18next';
import type { BrowserLeftOut } from '@/ipc/types';

const SHOWN_SITES = 6;

/** Says which sign-ins stayed behind because they are tied to this computer; null when none did. */
export function leftOutText(leftOut: BrowserLeftOut | undefined, t: TFunction): string | null {
  if (!leftOut || leftOut.kinds.length === 0) return null;
  if (leftOut.sites.length === 0) return t('accountTransfer.leftOutGeneric');
  const sites = leftOut.sites.slice(0, SHOWN_SITES).join(t('accountTransfer.siteSeparator'));
  const more = leftOut.sites.length - SHOWN_SITES;
  return more > 0
    ? t('accountTransfer.leftOutSitesMore', { sites, count: more })
    : t('accountTransfer.leftOutSites', { sites });
}
