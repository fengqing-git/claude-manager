// What every card of the tray is made of: who and what it is about, then its words in full or
// the first of them.
import type { LucideIcon } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useNow } from '@/lib/useFormat';
import { useWhen } from '../../useWhen';
import styles from './InboxCard.module.css';

/** Words longer than this start folded to their first lines. */
const LONG_FROM = 120;
const LONG_LINES = 5;

/** The face of a card from no one person: what it is about, as a small sign. */
export function Mark({ icon: Icon }: { icon: LucideIcon }) {
  return (
    <span className={styles.mark}>
      <Icon aria-hidden="true" />
    </span>
  );
}

/** Who it is from and what it is about; pressed it goes there. */
export function CardHead({
  face,
  who,
  about,
  at,
  task,
  isMarked,
  onOpen,
}: {
  face: ReactNode;
  who: string;
  about?: string | undefined;
  at: string;
  /** The task it opens, which the keyboard comes back to. */
  task?: string | undefined;
  /** Whether the keyboard finds `task` by this head: one head per task. */
  isMarked?: boolean;
  onOpen: (at: 'side' | 'middle') => void;
}) {
  const when = useWhen();
  const now = useNow(30_000);
  const words = [who, about].filter(Boolean).join(' · ');
  return (
    <Button
      className={styles.head}
      data-task-open={isMarked ? task : undefined}
      onPress={(event) => onOpen(event.metaKey || event.ctrlKey ? 'middle' : 'side')}
    >
      <span className={styles.face} aria-hidden="true">
        {face}
      </span>
      <span className={styles.from} title={words}>
        <span className={styles.who}>{who}</span>
        {about && (
          <>
            {' · '}
            <span className={styles.about}>{about}</span>
          </>
        )}
      </span>
      <span className={styles.time} title={when.clock(at)}>
        {when.short(at, now)}
      </span>
    </Button>
  );
}

/** Its words, the rest of a long one behind a press. */
export function CardText({ text }: { text: string }) {
  const { t } = useTranslation();
  const [isWhole, setIsWhole] = useState(false);
  const id = useId();
  const isLong = text.length > LONG_FROM || text.split('\n').length > LONG_LINES;
  return (
    <div className={styles.words}>
      <p id={id} className={styles.text} data-clamped={(isLong && !isWhole) || undefined}>
        {text}
      </p>
      {isLong && (
        <Button
          className={styles.whole}
          aria-expanded={isWhole}
          aria-controls={id}
          onPress={() => setIsWhole(!isWhole)}
        >
          {t(isWhole ? 'crewRail.tray.less' : 'crewRail.tray.more')}
        </Button>
      )}
    </div>
  );
}
