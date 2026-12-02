import { useTranslation } from 'react-i18next';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { tabActivityOf } from '@/features/claudeChat/tabActivity';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import type { UpdateInstallStage } from '@/ipc/client';
import { useNow } from '@/lib/useFormat';
import { minutesLeft, pendingOf, type UpdateWait } from './updateWait';

/** What the banner, the sheet and the settings row say about the wait: a line and its detail. */
export interface WaitWords {
  text: string;
  detail: string | null;
}

/** Windows: the one sentence that matters at each step of installing. */
const STAGE_WORDS = {
  preparing: 'appUpdate.stage.preparing',
  elevating: 'appUpdate.stage.elevatingDetail',
  applying: 'appUpdate.stage.applying',
  downloadingWhole: 'appUpdate.stage.downloadingWhole',
  stopping: 'appUpdate.stage.stoppingDetail',
  stoppingWithoutReopen: 'appUpdate.stage.noReopenDetail',
} as const satisfies Record<UpdateInstallStage, string>;

const NONE: readonly string[] = [];

export function useWaitWords(wait: UpdateWait): WaitWords | null {
  const { t } = useTranslation();
  const pending = wait.kind === 'waiting' ? pendingOf(wait) : NONE;
  // Of the turns still awaited, those stopped at a question.
  const asked = useChatStore(
    (state) => pending.filter((tabId) => tabActivityOf(state.chats[tabId]) === 'waiting').length,
  );
  const now = useNow(15_000, wait.kind === 'waiting' && wait.isRequired);
  switch (wait.kind) {
    case 'idle':
      return null;
    case 'waiting': {
      const parts = [
        pending.length === 0
          ? null
          : asked > 0
            ? t('appUpdate.waitingForAsked', { count: pending.length, asked })
            : t('appUpdate.waitingFor', { count: pending.length }),
        wait.isRequired ? t('appUpdate.waitingLeft', { minutes: minutesLeft(wait, now) }) : null,
      ].filter((part) => part !== null);
      return {
        text: t(wait.isRequired ? 'appUpdate.waitingRequired' : 'appUpdate.waiting', {
          version: wait.version,
        }),
        detail: parts.length > 0 ? parts.join(t('common.listSeparator')) : null,
      };
    }
    case 'installing':
      return {
        text: t('appUpdate.installingVersion', { version: wait.version }),
        detail: wait.stage ? t(STAGE_WORDS[wait.stage]) : null,
      };
    case 'stopped':
      return {
        text: t('appUpdate.stopped', { version: wait.version }),
        detail:
          wait.reason === 'timeout'
            ? t('appUpdate.stoppedTimeout', { minutes: Math.round(wait.waitedMs / 60_000) })
            : t('appUpdate.stoppedNewWork'),
      };
    case 'failed':
      return {
        text: t('appUpdate.outcome.failed', { version: wait.version }),
        detail: describeError(wait.error, currentLanguage()).title,
      };
  }
}
