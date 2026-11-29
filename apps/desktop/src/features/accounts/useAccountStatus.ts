import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { useBootProgress, useProxy } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { accessibleName, networkCutBy, stateLabel, stateTone, statusDetail } from './accountStatus';
import { isCopyBlocked } from './copyRestriction';

/**
 * Why the account can't start, in a few words: the company keeps this copy of its seat stopped
 * here. Undefined when it can start.
 */
export function useCantStart(view: InstanceView): string | undefined {
  const { t } = useTranslation();
  return isCopyBlocked(view.status) ? t('copyRestriction.blocked') : undefined;
}

/**
 * Everything views show about an account's state, kept current as time passes. An account that
 * can't start says why in place of what it last did.
 */
export function useAccountStatus(view: InstanceView) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(view.status.state.kind === 'running' ? 30_000 : 60_000);
  const proxy = useProxy(view.instance.proxyId);
  const progress = useBootProgress(view.instance.id);
  const cantStart = useCantStart(view);
  const { state } = view.status;
  const detail = statusDetail(view, {
    t,
    language: currentLanguage(),
    proxy,
    progress,
    now,
    duration: format.duration,
    relative: (timestamp) => format.relative(timestamp, now),
  });
  return {
    tone: networkCutBy(view.status) ? 'warn' : stateTone(state),
    label: stateLabel(state, t),
    detail: cantStart ? [cantStart] : detail,
    isCopyBlocked: isCopyBlocked(view.status),
    accessibleName: accessibleName(view, t, cantStart),
  };
}
