import { useId, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewDigestEntry } from '@/ipc/types';
import styles from './Daily.module.css';

const SHOWN = 5;

/** One part of the day: its tasks, each opening, the first few until more is asked for. */
export function DigestList({
  title,
  entries,
  detail,
  when,
  onOpen,
}: {
  title: string;
  entries: readonly CrewDigestEntry[];
  /** The line under a task's title. */
  detail: (entry: CrewDigestEntry) => string;
  /** The time at its end. */
  when: (entry: CrewDigestEntry) => string;
  onOpen: (goal: string, task: string) => void;
}) {
  const { t } = useTranslation();
  const [isAll, setAll] = useState(false);
  const titleId = useId();
  const listId = useId();
  if (entries.length === 0) return null;
  const shown = isAll ? entries : entries.slice(0, SHOWN);
  const more = entries.length - SHOWN;
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <h3 id={titleId} className={styles.title}>
        {title}
      </h3>
      <ul id={listId} className={styles.list}>
        {shown.map((entry) => (
          <li key={entry.task}>
            <Button className={styles.entry} onPress={() => onOpen(entry.goal, entry.task)}>
              <span className={styles.entryText}>
                <span className={styles.entryTitle}>
                  {entry.ref && <span className={styles.ref}>{entry.ref}</span>}
                  {entry.title}
                </span>
                <span className={styles.entryDetail}>{detail(entry)}</span>
              </span>
              <span className={styles.time}>{when(entry)}</span>
            </Button>
          </li>
        ))}
      </ul>
      {more > 0 && (
        <Button
          className={styles.more}
          aria-expanded={isAll}
          aria-controls={listId}
          onPress={() => setAll(!isAll)}
        >
          {isAll ? t('crewPanels.daily.less') : t('crewPanels.daily.more', { count: more })}
        </Button>
      )}
    </section>
  );
}
