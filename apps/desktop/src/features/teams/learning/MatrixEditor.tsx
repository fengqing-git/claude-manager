import { CircleAlert, Lock } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { toApiError } from '@/ipc/errors';
import { useTeamGoalMatrices } from '@/ipc/teamsQueries';
import type { Team, TeamCheckDef, TeamGoal, TeamMatrixCell, WorkPlatform } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { announce } from '@/ui/LiveRegion';
import { Sheet } from '@/ui/Sheet';
import { DEFAULT_CHECK_ID } from '../settings/projects/checkListModel';
import { useTeamChecks } from '../settings/projects/checksAdapter';
import { useTeamsNav } from '../useTeamsNav';
import styles from './MatrixEditor.module.css';
import {
  cellsToSave,
  draftSpot,
  finalIdsOf,
  type MatrixRefusal,
  matrixRefusalOf,
  sameCells,
  startDraft,
  toggleSpot,
} from './matrixDraft';
import { goalMatrix, goalProject } from './matrixModel';
import { checkNamer, matrixRefusalWords } from './matrixWords';
import { byPlatform, platformName, runnablePlatforms } from './platforms';
import { useSetGoalMatrix } from './useMatrixChanges';

/**
 * The person sets a goal's acceptance matrix: a grid of the project's checks by platform, each
 * spot ticked where the final acceptance must run it. A check that names its own platform has
 * only that column; the project's own final checks stay where they run unless moved. Saving
 * replaces the matrix (`teams.setGoalMatrix`); a refusal is marked on the spot at fault.
 */
export function MatrixEditor({
  team,
  goal,
  isOpen,
  onOpenChange,
}: {
  team: Team;
  goal: TeamGoal;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const showError = useErrorToast();
  const save = useSetGoalMatrix();
  const errorId = useId();
  const { data: matrices } = useTeamGoalMatrices(team.id);
  const { data: projects, isPending } = useTeamChecks(team);
  const matrix = goalMatrix(matrices, goal.id);
  const before = matrix?.cells ?? [];
  const checks = goalProject(projects, goal.folder ?? team.folders[0] ?? '')?.checks ?? [];
  const start = startDraft(before, checks);
  const [edits, setEdits] = useState<TeamMatrixCell[] | null>(null);
  const [refusal, setRefusal] = useState<MatrixRefusal | null>(null);
  const [wasOpen, setWasOpen] = useState(isOpen);
  // Each time it opens it starts from the matrix as it is now.
  if (wasOpen !== isOpen) {
    setWasOpen(isOpen);
    if (isOpen) {
      setEdits(null);
      setRefusal(null);
    }
  }
  const draft = edits ?? start.draft;
  const columns = [
    ...new Set([...runnablePlatforms(), ...before.map((cell) => cell.platform)]),
  ].sort(byPlatform);
  const cells = cellsToSave(before, draft, checks);
  const isRemoving = before.length > 0 && cells.length === 0;
  const isChanged = !sameCells(before, cells);
  const name = checkNamer(checks);
  const finals = finalIdsOf(checks);
  const dropped = start.dropped.map((id) => t('teams.board.quote', { text: id }));

  const toggle = (check: TeamCheckDef, platform: WorkPlatform) => {
    setEdits(toggleSpot(draft, check, platform, finals));
    setRefusal(null);
  };
  const submit = (close: () => void) =>
    save.mutate(
      { goal: goal.id, cells },
      {
        onSuccess: (saved) => {
          announce(
            saved.cells.length === 0
              ? t('teamsLearning.editor.removed')
              : t('teamsLearning.editor.saved'),
          );
          close();
        },
        onError: (error) => {
          const refused = matrixRefusalOf(toApiError(error), cells);
          if (refused) setRefusal(refused);
          else showError(error);
        },
      },
    );

  return (
    <Sheet
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      title={t('teamsLearning.editor.title')}
      description={t('teamsLearning.editor.description', { goal: goal.title })}
      size="medium"
      className={styles.sheet}
      footer={(close) => (
        <>
          <span className={styles.count}>
            {t('teamsLearning.editor.count', { count: draft.length })}
          </span>
          <Button onPress={close}>{t('teamsLearning.editor.cancel')}</Button>
          <Button
            variant={isRemoving ? 'destructive' : 'primary'}
            isDisabled={!isChanged}
            isPending={save.isPending}
            onPress={() => submit(close)}
          >
            {isRemoving ? t('teamsLearning.editor.remove') : t('teamsLearning.editor.save')}
          </Button>
        </>
      )}
    >
      {isPending ? (
        <p className={styles.quiet} role="status">
          {t('common.loading')}
        </p>
      ) : checks.length === 0 ? (
        <div className={styles.empty}>
          <p className={styles.quiet}>{t('teamsLearning.editor.noChecks')}</p>
          <Button
            size="small"
            onPress={() => {
              onOpenChange(false);
              go({ file: 'checks' }, { push: true });
            }}
          >
            {t('teamsLearning.editor.openChecks')}
          </Button>
        </div>
      ) : (
        <div className={styles.body}>
          {matrix?.setBy === 'leader' && (
            <p className={styles.note}>{t('teamsLearning.editor.leaderSet')}</p>
          )}
          {dropped.length > 0 && (
            <p className={styles.note} data-tone="warn">
              {t('teamsLearning.editor.dropped', {
                count: dropped.length,
                list: dropped.join(t('teamsDispatch.listJoin')),
              })}
            </p>
          )}
          <table className={styles.grid}>
            <caption className="visually-hidden">
              {t('teamsLearning.editor.description', { goal: goal.title })}
            </caption>
            <colgroup>
              <col />
              {columns.map((platform) => (
                <col key={platform} className={styles.platformColumn} />
              ))}
            </colgroup>
            <thead>
              <tr>
                <th scope="col" className={styles.head}>
                  {t('teamsLearning.editor.check')}
                </th>
                {columns.map((platform) => (
                  <th key={platform} scope="col" className={styles.head} data-platform="">
                    {platformName(platform)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {checks.map((check) => {
                const checkName = name(check.id);
                return (
                  <tr key={check.id} className={styles.row}>
                    <th scope="row" className={styles.rowHead}>
                      <span className={styles.rowName}>
                        <span
                          className={styles.name}
                          data-id={checkName === check.id ? '' : undefined}
                          title={checkName}
                        >
                          {checkName}
                        </span>
                        {checkName !== check.id && (
                          <code className={styles.id} title={check.id}>
                            {check.id}
                          </code>
                        )}
                        {check.id === DEFAULT_CHECK_ID && (
                          <span className={styles.finalTag}>
                            {t('teamsSettings.file.checkList.original')}
                          </span>
                        )}
                        {finals.has(check.id) && (
                          <span className={styles.finalTag}>{t('teamsLearning.editor.final')}</span>
                        )}
                      </span>
                    </th>
                    {columns.map((platform) => (
                      <td
                        key={platform}
                        className={styles.cell}
                        data-refused={
                          refusal?.cell?.check === check.id && refusal.cell.platform === platform
                            ? ''
                            : undefined
                        }
                      >
                        <SpotControl
                          check={check}
                          checkName={checkName}
                          platform={platform}
                          draft={draft}
                          finals={finals}
                          isRefused={
                            refusal?.cell?.check === check.id && refusal.cell.platform === platform
                          }
                          errorId={errorId}
                          onToggle={() => toggle(check, platform)}
                        />
                      </td>
                    ))}
                  </tr>
                );
              })}
            </tbody>
          </table>
          {refusal && (
            <p id={errorId} className={styles.refusal} role="alert">
              <CircleAlert aria-hidden="true" />
              {matrixRefusalWords(refusal, checks, t)}
            </p>
          )}
        </div>
      )}
    </Sheet>
  );
}

/** One spot of the grid: a box to tick, or why there is none to tick. */
function SpotControl({
  check,
  checkName,
  platform,
  draft,
  finals,
  isRefused,
  errorId,
  onToggle,
}: {
  check: TeamCheckDef;
  checkName: string;
  platform: WorkPlatform;
  draft: readonly TeamMatrixCell[];
  /** The project's own final checks, which run without a cell. */
  finals: ReadonlySet<string>;
  isRefused: boolean;
  errorId: string;
  onToggle: () => void;
}) {
  const { t } = useTranslation();
  const spot = draftSpot(draft, check, platform, finals);
  const where = platformName(platform);
  if (spot === 'always' || spot === 'elsewhere') {
    const words =
      spot === 'always'
        ? t('teamsLearning.editor.always', { platform: where })
        : t('teamsLearning.editor.elsewhere', {
            platform: platformName(check.platform ?? 'linux'),
          });
    return (
      <span className={styles.fixed} data-spot={spot} title={words}>
        {spot === 'always' ? <Lock aria-hidden="true" /> : <span aria-hidden="true">—</span>}
        <span className="visually-hidden">{words}</span>
      </span>
    );
  }
  return (
    <span
      className={styles.box}
      title={spot === 'full' ? t('teamsLearning.editor.full') : undefined}
    >
      <Checkbox
        aria-label={t('teamsLearning.editor.toggle', { platform: where, check: checkName })}
        isSelected={spot === 'on'}
        isDisabled={spot === 'full'}
        isInvalid={isRefused}
        aria-describedby={isRefused ? errorId : undefined}
        onChange={onToggle}
      />
    </span>
  );
}
