import { useId, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewProject, CrewWorker } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { meterSentence, resetShort, valueWords } from '../../lineup/quota/barWords';
import { QuotaTrack } from '../../lineup/quota/QuotaTrack';
import { barsOf, cardWindows, type QuotaBar } from '../../lineup/quota/quotaBars';
import { isAccount, workerKey } from '../../model/workers';
import { useWhen } from '../../useWhen';
import { useEngineOf, useWorkers } from '../../useWorkers';
import styles from './FlowQuota.module.css';

interface Row {
  key: string;
  name: string;
  /** Its week, or null while nothing was read of it. */
  bar: QuotaBar | null;
}

/** The week of all usage, else the fullest week of one model. */
function weekOf(worker: CrewWorker, now: number): QuotaBar | null {
  const weeks = barsOf(worker, now).filter((bar) => bar.window === 'weekly');
  return cardWindows(weeks).main[0] ?? null;
}

/** Each account the project's cards work with, once for each sign-in it works with. */
function useRows(project: CrewProject, now: number): Row[] {
  const { workerFor } = useWorkers();
  const engineOf = useEngineOf();
  return useMemo(() => {
    const seen = new Set<string>();
    const rows: Row[] = [];
    for (const member of project.members) {
      if (!isAccount(member.worker)) continue;
      const key = `${workerKey(member.worker)}/${engineOf(member.worker, member.engine)}`;
      if (seen.has(key)) continue;
      seen.add(key);
      const worker = workerFor(member);
      rows.push({
        key,
        name: worker?.name ?? member.workerName,
        bar: worker ? weekOf(worker, now) : null,
      });
    }
    return rows;
  }, [project.members, workerFor, engineOf, now]);
}

/**
 * Each account's week: how much is used and when it starts again. A bar is gray while there is
 * room and only takes a color once the week nearly runs out.
 */
export function FlowQuota({ project, now }: { project: CrewProject; now: number }) {
  const { t } = useTranslation();
  const format = useFormat();
  const when = useWhen();
  const titleId = useId();
  const rows = useRows(project, now);
  if (rows.length === 0) return null;
  return (
    <section className={styles.quota} aria-labelledby={titleId}>
      <h4 id={titleId} className={styles.title}>
        {t('crewPanels.flow.quota')}
      </h4>
      <ul className={styles.list}>
        {rows.map(({ key, name, bar }) => (
          <li key={key} className={styles.row} data-tone={bar?.tone}>
            <span className={styles.name} title={name}>
              {name}
            </span>
            {bar ? (
              <>
                <QuotaTrack bar={bar} className={styles.track} />
                <span className={styles.value} aria-hidden="true">
                  {valueWords(t, bar)}
                </span>
                <span className={styles.reset} aria-hidden="true">
                  {resetShort(t, bar, now, format.locale)}
                </span>
                <span className="visually-hidden">
                  {meterSentence(t, bar, now, format.locale, (at) => when.ago(at, now))}
                </span>
              </>
            ) : (
              <span className={styles.none}>{t('crewPanels.daily.noReading')}</span>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}
