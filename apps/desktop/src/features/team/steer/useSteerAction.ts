import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { accountOf } from '@/features/team/collaborator';
import { canPause, isWorking } from '@/features/team/jobState';
import { useTeamJobAction } from '@/ipc/mutations';
import type { TeamJob, TeamSteerWhen } from '@/ipc/types';
import { shortcutLabel } from '@/lib/platform';
import type { SteerAction, SteerChoice } from './SteerControls';
import type { SteerMode } from './steerMode';

const SEND_KEYS = '↩';
const URGENT_KEYS = '⌘↩';
/** Right after a send the button stays Send a moment: a second click must not pause the task. */
const SETTLE_MS = 900;

/**
 * The box's one button: with something written it sends it, the way the task takes messages;
 * with nothing written while the task runs it pauses the task at the end of its step, as the
 * task's own Pause does. A helper that can't read while it works gets the choice of when.
 */
export function useSteerAction(
  job: TeamJob,
  mode: SteerMode,
  helper: string,
  draft: { hasContent: boolean; canSend: boolean },
  send: (when: TeamSteerWhen) => void,
): { action: SteerAction; choices?: SteerChoice[]; settle: () => void } {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const pause = useTeamJobAction('team.pause', {
    onError: (error) => showError(error, { instanceId: accountOf(job) }),
  });
  const [isSettling, setIsSettling] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const settle = () => {
    window.clearTimeout(timer.current);
    setIsSettling(true);
    timer.current = window.setTimeout(() => setIsSettling(false), SETTLE_MS);
  };
  if (isWorking(job.state) && !draft.hasContent && !isSettling) {
    const isPausing = job.state === 'pausing' || pause.isPending;
    return {
      action: {
        kind: 'stop',
        label: isPausing ? t('team.state.pausing') : t('teamSteer.pause'),
        description: isPausing ? undefined : t('teamSteer.pauseHint', { helper }),
        isDisabled: isPausing || !canPause(job.state),
        onPress: () => pause.mutate({ job: job.id }),
      },
      settle,
    };
  }
  if (mode.kind !== 'queued') {
    return {
      action: {
        kind: 'send',
        label: t('chat.send'),
        keys: SEND_KEYS,
        isDisabled: !draft.canSend,
        onPress: () => send('now'),
      },
      settle,
    };
  }
  const urgentKeys = shortcutLabel(URGENT_KEYS);
  return {
    action: {
      kind: 'send',
      label: t('teamSteer.afterStep'),
      description: t('teamSteer.afterStepHint', { helper }),
      keys: SEND_KEYS,
      isDisabled: !draft.canSend,
      onPress: () => send('after_run'),
    },
    choices: [
      {
        id: 'after_run',
        label: t('teamSteer.afterStep'),
        description: t('teamSteer.afterStepHint', { helper }),
        keys: SEND_KEYS,
        onPress: () => send('after_run'),
      },
      {
        id: 'interrupt',
        label: t('teamSteer.interrupt'),
        description: t('teamSteer.interruptHint', { helper }),
        keys: urgentKeys,
        onPress: () => send('interrupt'),
      },
    ],
    settle,
  };
}
