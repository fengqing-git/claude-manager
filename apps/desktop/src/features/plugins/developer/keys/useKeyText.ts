import { useTranslation } from 'react-i18next';
import { formatDay } from '@/features/sharePages/pageText';
import { DEVELOPER_KEY_SCOPES, type DeveloperKey, type DeveloperKeyScope } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { SCOPE_TEXT, stateOf } from './keyDraft';

const WEEK = 7 * 24 * 3_600_000;

/** The words around a key: what it may do, and when it was made, runs out and was last used. */
export function useKeyText() {
  const { t } = useTranslation();
  const format = useFormat();
  const day = (timestamp: string, now: number) => formatDay(timestamp, now, format.locale);

  return {
    /** In the store's order, however they were chosen: 「管理插件、回覆評論、查看數據」. */
    scopes: (scopes: readonly DeveloperKeyScope[]) =>
      format.list(
        DEVELOPER_KEY_SCOPES.filter((scope) => scopes.includes(scope)).map((scope) =>
          t(`developer.keys.scope.${SCOPE_TEXT[scope]}.short`),
        ),
      ),
    /** Made, then revoked, run out or running out, then last used. */
    dates: (key: DeveloperKey, now: number): string[] => {
      const state = stateOf(key, now);
      const end =
        state === 'revoked'
          ? t('developer.keys.revokedOn', { date: day(key.revokedAt ?? key.expiresAt, now) })
          : state === 'expired'
            ? t('developer.keys.expiredOn', { date: day(key.expiresAt, now) })
            : t('developer.keys.expiresOn', { date: day(key.expiresAt, now) });
      const used = key.lastUsedAt
        ? t('developer.keys.lastUsed', {
            time:
              now - Date.parse(key.lastUsedAt) < WEEK
                ? format.relative(key.lastUsedAt, now)
                : day(key.lastUsedAt, now),
          })
        : t('developer.keys.neverUsed');
      return [t('developer.keys.createdOn', { date: day(key.createdAt, now) }), end, used];
    },
  };
}
