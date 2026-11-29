import { CircleAlert } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import type { ToolChild } from '../chatModel';
import { ICON_SM } from '../kit/icons';
import { Caret } from '../tasks/TaskCard';
import { refusalSentence, refusalWords } from './refusal';
import styles from './TeamRefusal.module.css';
import { useTaskLookup } from './useTaskLookup';

/**
 * A work-order call the daemon refused: one plain sentence in the person's language, and the
 * daemon's own words for Claude under 詳細資訊, as other refused calls keep their detail.
 */
export function TeamRefusal({
  item,
  title,
  headId,
}: {
  item: ToolChild;
  /** A heading over the sentence, when the refusal stands for a whole card. */
  title?: string;
  headId?: string;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const find = useTaskLookup();
  const panel = useId();
  const [isOpen, setIsOpen] = useState(false);
  const known = (ref: string) => {
    const job = find(ref);
    return job ? { title: job.title } : null;
  };
  const sentence = refusalSentence(item, t, { known, list: format.list });
  const words = refusalWords(item.output);
  return (
    <div className={styles.refusal}>
      {title && (
        <p id={headId} className={styles.title}>
          <CircleAlert {...ICON_SM} aria-hidden="true" />
          <span>{title}</span>
        </p>
      )}
      <p className={styles.sentence} data-inset={title ? true : undefined}>
        {!title && <CircleAlert {...ICON_SM} aria-hidden="true" />}
        <span>{sentence}</span>
      </p>
      {words && (
        <div className={styles.details} data-inset={title ? true : undefined}>
          <button
            type="button"
            className={styles.fold}
            aria-expanded={isOpen}
            aria-controls={panel}
            onClick={() => setIsOpen((open) => !open)}
          >
            <Caret isOpen={isOpen} />
            {t('common.details')}
          </button>
          {isOpen && (
            <p id={panel} className={styles.words}>
              {words}
            </p>
          )}
        </div>
      )}
    </div>
  );
}
