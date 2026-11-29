// Words the 協作 page shares: why a task or 監工 changed hands, how a member stands, a time.
import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import type { TeamHandoverCause, TeamQuotaWindow, TeamWorkerState } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';

export function causeWord(cause: TeamHandoverCause | undefined, t: TFunction): string {
  return cause ? t(`teams.cause.${cause}`) : t('teams.cause.other');
}

export function stateWord(state: TeamWorkerState, t: TFunction): string {
  return t(`teams.workerState.${state}`);
}

export function windowWord(window: TeamQuotaWindow, t: TFunction): string {
  return t(`teams.window.${window}`);
}

/** 「14:32」 today, else the date and time; 「剛剛」 for what just happened. */
export function useWhen() {
  const format = useFormat();
  const { t } = useTranslation();
  const clock = (at: string | number) => {
    const when = new Date(at);
    const isToday = when.toDateString() === new Date().toDateString();
    return isToday
      ? new Intl.DateTimeFormat(format.locale, {
          hour: '2-digit',
          minute: '2-digit',
          hourCycle: 'h23',
        }).format(when)
      : new Intl.DateTimeFormat(format.locale, {
          month: 'numeric',
          day: 'numeric',
          hour: '2-digit',
          minute: '2-digit',
          hourCycle: 'h23',
        }).format(when);
  };
  return {
    clock,
    relative: (at: string | number, now?: number) => format.relative(at, now),
    /** 「今天 14:02 開始」 */
    started: (at: string) => {
      const when = new Date(at);
      const isToday = when.toDateString() === new Date().toDateString();
      return isToday
        ? t('teams.when.startedToday', { time: clock(at) })
        : t('teams.when.started', { time: clock(at) });
    },
  };
}
