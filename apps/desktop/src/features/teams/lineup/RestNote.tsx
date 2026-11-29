import { Clock, LogIn, MemoryStick, Pause, Play, Unplug } from 'lucide-react';
import { useId } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useEndRest } from '@/ipc/mutations';
import type { TeamMemberRef, TeamWorkerRest } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { showToast } from '@/ui/Toast';
import { canEndRest, endRestOf, isHold } from './lineupModel';
import styles from './RestNote.module.css';
import { restHint, restText } from './seatWords';

/**
 * Why the scheduler gives a member nothing new for now, and until when, with what that means for
 * its tasks. A usage limit or failed starts may be over sooner than it said: 「現在試試」 ends
 * that rest now (`team.endRest`); a limit it is still at, or a start that fails again, rests it
 * again. Other rests end only when what holds them is over.
 */
export function RestNote({
  rest,
  worker,
  name,
  now,
}: {
  rest: TeamWorkerRest;
  worker: TeamMemberRef;
  name: string;
  now: number;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const showError = useErrorToast();
  const textId = useId();
  const tryId = useId();
  const tryHint = t(
    rest.reason === 'start_failures' ? 'team.who.tryNowStartFailures' : 'team.who.tryNowQuota',
  );
  const end = useEndRest({
    onError: (error) => showError(error),
    onSuccess: () =>
      showToast({
        title: t('team.who.tryNowDone', { name }),
        description: tryHint,
        tone: 'success',
      }),
  });
  const time = rest.until ? format.clock(rest.until, now) : '';
  const Icon =
    rest.reason === 'sign_in_ended'
      ? LogIn
      : rest.reason === 'memory_low'
        ? MemoryStick
        : rest.reason === 'held'
          ? Pause
          : isHold(rest)
            ? Unplug
            : Clock;
  const isEndable = canEndRest(rest);
  return (
    <section
      className={styles.rest}
      data-reason={rest.reason}
      data-endable={isEndable || undefined}
      aria-label={t('team.who.restFact')}
    >
      <p id={textId} className={styles.text}>
        <Icon aria-hidden="true" className={styles.icon} />
        <span>{restText(t, rest, time)}</span>
      </p>
      <p className={styles.hint}>{restHint(t, rest)}</p>
      {isEndable && (
        <div className={styles.action}>
          <Button
            className={styles.tryNow}
            isPending={end.isPending}
            aria-describedby={`${textId} ${tryId}`}
            onPress={() => end.mutate(endRestOf(worker))}
          >
            <Play aria-hidden="true" />
            {t('team.who.tryNow')}
          </Button>
          <span id={tryId} className={styles.tryHint}>
            {tryHint}
          </span>
        </div>
      )}
    </section>
  );
}
