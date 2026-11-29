import { useTranslation } from 'react-i18next';
import type { TeamMergeItem } from '@/ipc/types';
import { useTeamsNav } from '../useTeamsNav';
import styles from './Integration.module.css';
import { MergeMark } from './MergeMark';
import { RetryMerge } from './RetryMerge';

/** The goal's accepted tasks in the order they merge, each with its mark; a task opens. */
export function MergeQueue({
  items,
  titleOf,
}: {
  items: readonly TeamMergeItem[];
  titleOf: (job: string) => string | undefined;
}) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  if (items.length === 0) return null;
  return (
    <div className={styles.queue}>
      <p className={styles.queueHead}>{t('teamsIntegration.panel.queue')}</p>
      <ol className={styles.queueList}>
        {items.map((item) => {
          const title = titleOf(item.job) ?? t('teamsIntegration.someTask');
          return (
            <li key={item.job} className={styles.queueItem}>
              <MergeMark item={item} />
              <button
                type="button"
                className={styles.queueTitle}
                title={title}
                onClick={() => go({ job: item.job }, { push: true })}
              >
                {title}
              </button>
              <RetryMerge item={item} title={title} isCompact />
            </li>
          );
        })}
      </ol>
    </div>
  );
}
