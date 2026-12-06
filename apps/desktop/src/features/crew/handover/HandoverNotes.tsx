import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewHandoverNote } from '@/ipc/types';
import { Disclosure } from '@/ui/Disclosure';
import { useWhen } from '../useWhen';
import styles from './Handover.module.css';

function Note({ note, now }: { note: CrewHandoverNote; now: number }) {
  const { t } = useTranslation();
  const when = useWhen();
  return (
    <article className={styles.note}>
      <header className={styles.noteHead}>
        <span className={styles.noteBy}>{note.by}</span>
        <time className={styles.noteTime} dateTime={note.at} title={when.clock(note.at)}>
          {when.ago(note.at, now)}
        </time>
        <span className={styles.tag}>{t(`crew.cause.${note.cause}`)}</span>
      </header>
      <p className={styles.noteText}>{note.text}</p>
    </article>
  );
}

/** What the goal's leads wrote before a planned switch: the latest whole, the earlier on request. */
export function HandoverNotes({ notes, now }: { notes: readonly CrewHandoverNote[]; now: number }) {
  const { t } = useTranslation();
  const titleId = useId();
  const [latest, ...older] = notes;
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <h3 id={titleId} className={styles.title}>
        {t('crewPanels.handover.notes.title')}
      </h3>
      {latest ? (
        <Note note={latest} now={now} />
      ) : (
        <p className={styles.none}>{t('crewPanels.handover.notes.none')}</p>
      )}
      {older.length > 0 && (
        <Disclosure
          level={4}
          className={styles.older}
          title={t('crewPanels.handover.notes.older', { count: older.length })}
        >
          <div className={styles.olderNotes}>
            {older.map((note) => (
              <Note key={`${note.at} ${note.by}`} note={note} now={now} />
            ))}
          </div>
        </Disclosure>
      )}
    </section>
  );
}
