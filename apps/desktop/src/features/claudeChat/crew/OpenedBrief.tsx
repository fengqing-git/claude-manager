import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import styles from './OpenedBrief.module.css';

/** Lines of a brief past this fold away until the person asks for the rest. */
const FOLDED_LINES = 8;
const FOLDED_CHARS = 600;

/**
 * What another goal's 駕駛員 wrote for the lead of the goal it opened: quoted as that lead's words,
 * never the person's, a long one folded to its first lines.
 */
export function OpenedBrief({ text }: { text: string }) {
  const { t } = useTranslation();
  const id = useId();
  const [isWhole, setIsWhole] = useState(false);
  const isLong = text.split('\n').length > FOLDED_LINES || text.length > FOLDED_CHARS;
  return (
    <div className={styles.brief}>
      <blockquote id={id} className={styles.text} data-folded={(isLong && !isWhole) || undefined}>
        {text}
      </blockquote>
      {isLong && (
        <button
          type="button"
          className={styles.more}
          aria-expanded={isWhole}
          aria-controls={id}
          onClick={() => setIsWhole(!isWhole)}
        >
          {t(isWhole ? 'subSession.brief.showLess' : 'subSession.brief.showMore')}
        </button>
      )}
    </div>
  );
}
