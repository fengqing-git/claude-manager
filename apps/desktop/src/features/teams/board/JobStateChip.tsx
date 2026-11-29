import { useTranslation } from 'react-i18next';
import type { TeamJob } from '@/ipc/types';
import type { OpenCards } from '../dispatch/cards';
import { useOpenCards } from '../dispatch/useOpenCards';
import { cardStanding, standingTone } from '../model/standing';
import { useWhen } from '../words';
import styles from './JobStateChip.module.css';

/** A task's state as a small capsule in its tone: 進行中, 待驗收, 暫停 · 18:40 續做… */
export function JobStateChip({ job }: { job: TeamJob }) {
  const open = useOpenCards(job.place?.team);
  const words = useStandingWord(open);
  const standing = cardStanding(job, open);
  return (
    <span className={styles.chip} data-tone={standingTone(standing)}>
      {words(job)}
    </span>
  );
}

/** `open`: the team's open suggestion cards, which decide whether a task waits on the person. */
export function useStandingWord(open?: OpenCards): (job: TeamJob) => string {
  const { t } = useTranslation();
  const when = useWhen();
  return (job) => {
    const standing = cardStanding(job, open);
    if (standing === 'quotaWait' && job.waiting?.until) {
      return t('teams.standing.quotaWaitUntil', { time: when.clock(job.waiting.until) });
    }
    return t(`teams.standing.${standing}`);
  };
}
