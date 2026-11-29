import { Grid2x2Check } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamGoalMatrices, useTeamIntegrations } from '@/ipc/teamsQueries';
import type { Team, TeamGoal, TeamsProject } from '@/ipc/types';
import { Button } from '@/ui/Button';
import matrixStyles from '../learning/Matrix.module.css';
import { MatrixStrip } from '../learning/MatrixStrip';
import {
  goalMatrix,
  goalProject,
  matrixIntegration,
  runnableFinalChecksOf,
} from '../learning/matrixModel';
import { checkNamer } from '../learning/matrixWords';
import { useTeamChecks } from '../settings/projects/checksAdapter';
import styles from './Integration.module.css';
import { IntegrationStrip } from './IntegrationStrip';
import { goalIntegrations } from './integrationModel';

/** The checks' names by id, from the team's projects (the id where a check has none). */
function namesOf(projects: readonly TeamsProject[] | undefined): (id: string) => string {
  return checkNamer(projects?.flatMap((project) => project.checks ?? []));
}

/**
 * Under a goal's head: its integration branch in each repository (docs/team-dispatch.md, phase
 * 2) — how much is merged, what it does now, its last checks — with 「合併到 <分支>」, and the
 * goal's acceptance matrix (phase 3) beside its own repository's. Nothing shows before the goal
 * has a branch or a matrix, or from a daemon that predates them.
 */
export function IntegrationPanel({
  team,
  goal,
  onEditMatrix,
}: {
  team: Team;
  goal: TeamGoal;
  onEditMatrix: () => void;
}) {
  const { t } = useTranslation();
  const { data: integrations } = useTeamIntegrations(team.id);
  const { data: matrices } = useTeamGoalMatrices(team.id);
  const { data: jobs } = useTeamJobs();
  const { data: projects } = useTeamChecks(team);
  const checkName = namesOf(projects);
  const shown = goalIntegrations(integrations, goal.id);
  const matrix = goalMatrix(matrices, goal.id);
  const folder = goal.folder ?? team.folders[0] ?? '';
  const home = matrixIntegration(shown, folder);
  const checks = goalProject(projects, folder)?.checks;
  if (shown.length === 0 && !matrix) return null;
  // Unknown until read: a branch is taken to run checks rather than said to run none.
  // A check this computer cannot run is skipped, as if it were not there.
  const hasFinalChecks = (repository: string) =>
    projects === undefined ||
    runnableFinalChecksOf(goalProject(projects, repository)?.checks).length > 0;
  const none = Array.isArray(matrices) && !matrix && (
    <p className={matrixStyles.none}>
      <span className={matrixStyles.noneText}>
        <Grid2x2Check aria-hidden="true" />
        {hasFinalChecks(folder)
          ? t('teamsLearning.matrix.none')
          : t('teamsLearning.matrix.noneNoFinal')}
      </span>
      <Button
        size="small"
        variant="plain"
        aria-label={t('teamsLearning.matrix.editLabel', { goal: goal.title })}
        onPress={onEditMatrix}
      >
        {t('teamsLearning.matrix.edit')}
      </Button>
    </p>
  );
  return (
    <div className={styles.panel}>
      {shown.map((integration) => {
        const isHome = integration === home;
        return (
          <IntegrationStrip
            key={integration.repository}
            integration={integration}
            jobs={jobs}
            checkName={checkName}
            showsFolder={shown.length > 1}
            hasFinalChecks={(isHome && matrix !== null) || hasFinalChecks(integration.repository)}
            hidesFinalChecks={isHome && matrix !== null}
            note={isHome ? none : undefined}
          />
        );
      })}
      {matrix && (
        <MatrixStrip
          goal={goal}
          matrix={matrix}
          integration={home}
          checks={checks}
          checkName={checks ? checkNamer(checks) : checkName}
          jobs={jobs}
          onEdit={onEditMatrix}
        />
      )}
    </div>
  );
}
