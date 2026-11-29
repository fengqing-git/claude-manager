import { ChevronDown, Grid2x2Check } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { TeamCheckDef, TeamGoal, TeamGoalMatrix, TeamIntegration, TeamJob } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import integrationStyles from '../integration/Integration.module.css';
import styles from './Matrix.module.css';
import { MatrixTable } from './MatrixTable';
import { matrixView } from './matrixModel';
import { tallyWords } from './matrixWords';

/**
 * A goal's acceptance matrix beside its integration branch, as one quiet line: how its cells
 * stand (「4／6 通過，1 格沒過」), whether 監工 set it, and 「設定」. The table opens below on
 * request.
 */
export function MatrixStrip({
  goal,
  matrix,
  integration,
  checks,
  checkName,
  jobs,
  onEdit,
}: {
  goal: TeamGoal;
  matrix: TeamGoalMatrix;
  /** The goal's own repository's branch, whose head the results are measured against. */
  integration: TeamIntegration | undefined;
  /** The goal's project's list; unknown until read. */
  checks: readonly TeamCheckDef[] | undefined;
  checkName: (id: string) => string;
  jobs: readonly TeamJob[] | undefined;
  onEdit: () => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const tableId = useId();
  const [isOpen, setOpen] = useState(false);
  const view = matrixView(matrix, { head: integration?.head, checks });
  const tally = tallyWords(view.tally, t, format.list);
  return (
    <section
      className={styles.matrix}
      aria-label={t('teamsLearning.matrix.label', { goal: goal.title })}
    >
      <div className={integrationStyles.strip}>
        <span className={styles.title}>
          <Grid2x2Check aria-hidden="true" />
          <span>{t('teamsLearning.matrix.title')}</span>
        </span>
        {view.isLeaderSet && (
          <span className={styles.byLeader} title={t('teamsLearning.matrix.byLeaderHint')}>
            {t('teamsLearning.matrix.byLeader')}
          </span>
        )}
        <span className={integrationStyles.status} data-tone={tally.tone} role="status">
          <span className={integrationStyles.dot} data-tone={tally.tone} aria-hidden="true" />
          <span className={integrationStyles.statusText} title={tally.text}>
            {tally.text}
          </span>
        </span>
        <span className={integrationStyles.actions}>
          <Button
            size="small"
            variant="plain"
            aria-label={t('teamsLearning.matrix.editLabel', { goal: goal.title })}
            onPress={onEdit}
          >
            {t('teamsLearning.matrix.edit')}
          </Button>
          <IconButton
            label={isOpen ? t('teamsLearning.matrix.hide') : t('teamsLearning.matrix.show')}
            icon={
              <ChevronDown className={integrationStyles.chevron} data-open={isOpen || undefined} />
            }
            size="small"
            aria-expanded={isOpen}
            aria-controls={tableId}
            onPress={() => setOpen(!isOpen)}
          />
        </span>
      </div>
      <div id={tableId}>
        <Collapse isOpen={isOpen}>
          <div className={integrationStyles.details}>
            <MatrixTable view={view} checkName={checkName} integration={integration} jobs={jobs} />
          </div>
        </Collapse>
      </div>
    </section>
  );
}
