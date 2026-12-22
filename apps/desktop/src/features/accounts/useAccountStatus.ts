import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { useBootProgress, useDiskMove, useProxy } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import {
  accessibleName,
  missingDisk,
  networkCutBy,
  stateLabel,
  stateTone,
  statusDetail,
} from './accountStatus';
import { isCopyBlocked } from './copyRestriction';

/**
 * Why the account can't start, in a few words: the company keeps this copy of its seat stopped
 * here, its sandbox is being moved, or the disk it is on is missing. Undefined when it can start.
 */
export function useCantStart(view: InstanceView): string | undefined {
  const { t } = useTranslation();
  const { status } = view;
  if (isCopyBlocked(status)) return t('copyRestriction.blocked');
  if (status.state.kind === 'moving') return stateLabel(status.state, t);
  const missing = missingDisk(status);
  return missing && t(`disks.missing.${missing.cause}.status`);
}

/**
 * Everything views show about an account's state, kept current as time passes. An account that
 * can't start says why in place of what it last did; a missing disk takes the state's place, with
 * since when.
 */
export function useAccountStatus(view: InstanceView) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(view.status.state.kind === 'running' ? 30_000 : 60_000);
  const proxy = useProxy(view.instance.proxyId);
  const progress = useBootProgress(view.instance.id);
  const move = useDiskMove(view.instance.id);
  const cantStart = useCantStart(view);
  const { state } = view.status;
  const diskMissing = missingDisk(view.status);
  const label = diskMissing && cantStart ? cantStart : stateLabel(state, t);
  // Said after the state, unless the state itself says it.
  const reason = cantStart === label ? undefined : cantStart;
  const detail = diskMissing
    ? [t('disks.missing.since', { time: format.clock(diskMissing.since, now) })]
    : statusDetail(view, {
        t,
        language: currentLanguage(),
        proxy,
        progress,
        move,
        now,
        duration: format.duration,
        relative: (timestamp) => format.relative(timestamp, now),
      });
  return {
    tone: diskMissing || networkCutBy(view.status) ? ('warn' as const) : stateTone(state),
    label,
    detail: reason ? [reason] : detail,
    isCopyBlocked: isCopyBlocked(view.status),
    /** Why its sandbox can't be reached; undefined while it can. */
    diskMissing,
    accessibleName: accessibleName(view, t, reason, label),
  };
}
