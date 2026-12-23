import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import { useNow } from '../useNow';
import { limitSpan, type UsageLimit } from './limitModel';

const LOOK_AGAIN_MS = 15_000;

/**
 * Whether the limit has room again. It looks every so often until then: a timer set for the time
 * itself would come late after the computer slept.
 */
export function useHasReset(limit: UsageLimit | null): boolean {
  const at = limit?.resetsAt ?? null;
  const isAhead = at !== null && at > Date.now();
  useNow(isAhead, LOOK_AGAIN_MS);
  return at !== null && !isAhead;
}

/** Which limit is used up and, when known, until when: 「5 小時額度用完了，上午11:00 恢復」. */
export function useLimitWords(limit: UsageLimit | null): string {
  const { t } = useTranslation();
  const format = useFormat();
  if (!limit) return '';
  const used = t(`chat.limit.used.${limitSpan(limit.window)}`);
  if (limit.resetsAt === null) return used;
  return t('chat.limit.until', { used, time: format.clock(limit.resetsAt) });
}
