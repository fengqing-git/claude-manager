import { Info } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ICON_SM } from '../kit/icons';
import styles from './Refusal.module.css';

/** Why the worktree's isolation refused a call: the view's sentence, then the CLI's own words. */
export function Refusal({
  words,
  isExplained,
  isCompact,
}: {
  words: string;
  isExplained: boolean;
  isCompact?: boolean;
}) {
  const { t } = useTranslation();
  if (isExplained && !words) return null;
  return (
    <div className={styles.refusal} data-compact={isCompact || undefined}>
      {!isExplained && (
        <p className={styles.title}>
          <Info {...ICON_SM} className={styles.icon} />
          <span>{t('chat.worktree.row.blocked')}</span>
        </p>
      )}
      {words && (
        <p className={styles.words} data-inset={!isExplained || undefined}>
          {words}
        </p>
      )}
    </div>
  );
}

/** On a line that holds a refused call and says something else: the reason, a glance away. */
export function RefusedMark() {
  const { t } = useTranslation();
  const reason = t('chat.worktree.row.blocked');
  return (
    <span className={styles.mark} title={reason}>
      <Info {...ICON_SM} />
      <span className="visually-hidden">{reason}</span>
    </span>
  );
}
