import { CircleAlert, CircleMinus, TriangleAlert } from 'lucide-react';
import { useState } from 'react';
import { Button as AriaButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import type { DevProblem, DevSeverity } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import styles from './BuildFailure.module.css';
import { problemPlace } from './buildText';

/** Compilers can list hundreds; the rest wait behind a button. */
const SHOWN_AT_FIRST = 20;

const ICONS = {
  error: CircleAlert,
  warning: TriangleAlert,
  ignored: CircleMinus,
} as const satisfies Record<DevSeverity, unknown>;

/**
 * What the checks and the compiler found, in their own words: each with how serious it is and
 * the place in the code, which shows the file in Finder.
 */
export function ProblemList({ problems, folder }: { problems: DevProblem[]; folder: string }) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const [isShowingAll, setShowingAll] = useState(false);
  const shown = isShowingAll ? problems : problems.slice(0, SHOWN_AT_FIRST);
  const reveal = (file: string) => void host.revealInFinder(file, [folder]).catch(showError);

  return (
    <div className={styles.problems}>
      <ul
        className={styles.problemList}
        aria-label={t('developer.failure.problems', { count: problems.length })}
      >
        {shown.map((problem, index) => {
          const Icon = ICONS[problem.severity] ?? CircleAlert;
          const place = problemPlace(problem, folder);
          const file = problem.file;
          return (
            // Problems have no identity of their own; their order never changes.
            // biome-ignore lint/suspicious/noArrayIndexKey: see above
            <li key={index} className={styles.problem} data-severity={problem.severity}>
              <span
                className={styles.severity}
                role="img"
                aria-label={t(`developer.failure.severity.${problem.severity}`)}
              >
                <Icon aria-hidden="true" />
              </span>
              <span className={styles.problemText}>
                <span className={styles.problemMessage}>{problem.message}</span>
                {place && file && (
                  <AriaButton
                    className={styles.place}
                    aria-label={t(
                      isWindows() ? 'developer.failure.windows.reveal' : 'developer.failure.reveal',
                      { place },
                    )}
                    onPress={() => reveal(file)}
                  >
                    {place}
                  </AriaButton>
                )}
              </span>
            </li>
          );
        })}
      </ul>
      {shown.length < problems.length && (
        <Button size="small" variant="plain" onPress={() => setShowingAll(true)}>
          {t('developer.failure.more', { count: problems.length - shown.length })}
        </Button>
      )}
    </div>
  );
}
