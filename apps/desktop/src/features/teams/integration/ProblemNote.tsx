import { TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { TeamIntegrationProblem } from '@/ipc/types';
import { FileList } from './FileList';
import styles from './Integration.module.css';
import { pathsOf } from './integrationModel';
import type { ProblemWords } from './integrationWords';

/**
 * What stops the branch from going on by itself and what to do about it; a sync conflict lists
 * its files (the daemon's note), any other problem shows git's own words.
 */
export function ProblemNote({
  problem,
  words,
  note,
}: {
  problem: TeamIntegrationProblem;
  words: ProblemWords;
  note: string | undefined;
}) {
  const { t } = useTranslation();
  const files = problem === 'sync_conflict' ? pathsOf(note) : [];
  return (
    <div className={styles.problem}>
      <TriangleAlert className={styles.problemIcon} aria-hidden="true" />
      <div className={styles.problemBody}>
        <p className={styles.problemTitle}>{words.title}</p>
        <p className={styles.problemText}>{words.fix}</p>
        {files.length > 0 && <FileList files={files} />}
        {note && files.length === 0 && (
          <p className={styles.note}>
            <span className="visually-hidden">{t('teamsIntegration.problem.note')}</span>
            {note}
          </p>
        )}
      </div>
    </div>
  );
}
