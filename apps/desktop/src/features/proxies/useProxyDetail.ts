import { useTranslation } from 'react-i18next';

const SEPARATOR = ' · ';

/**
 * How a proxy connects, as the background service words it ("REALITY · Vision"): names that read
 * the same in every language, except "chained", which is translated here.
 */
export function useProxyDetail(detail: string | null | undefined): string | null {
  const { t } = useTranslation();
  if (!detail) return null;
  return detail
    .split(SEPARATOR)
    .map((part) => (part === 'chained' ? t('proxies.chained') : part))
    .join(SEPARATOR);
}
