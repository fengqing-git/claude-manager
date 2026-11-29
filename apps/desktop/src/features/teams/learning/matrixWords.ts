// What a goal's acceptance matrix says, in the interface's words: how its cells stand in one
// phrase, each spot as a screen reader hears it, and why the daemon refused an edit.
import type { TFunction } from 'i18next';
import type { TeamCheckDef, WorkPlatform } from '@/ipc/types';
import type { MatrixRefusal } from './matrixDraft';
import type { MatrixSpot, MatrixTally } from './matrixModel';
import { platformName } from './platforms';

export type TallyTone = 'ok' | 'warn' | 'quiet';

/**
 * The matrix in a phrase: 「每一格都通過」, 「還沒跑過」, or how many passed and what is left
 * (「4／6 通過，1 格沒過、1 格是舊的」).
 */
export function tallyWords(
  tally: MatrixTally,
  t: TFunction,
  list: (items: readonly string[]) => string,
): { text: string; tone: TallyTone } {
  if (tally.total > 0 && tally.passed === tally.total) {
    return { text: t('teamsLearning.matrix.tally.allPassed'), tone: 'ok' };
  }
  if (tally.notRun === tally.total) {
    return { text: t('teamsLearning.matrix.tally.notYet'), tone: 'quiet' };
  }
  const issues = (
    [
      ['failed', tally.failed],
      ['didNotRun', tally.didNotRun],
      ['stale', tally.stale],
      ['notRun', tally.notRun],
    ] as const
  )
    .filter(([, count]) => count > 0)
    .map(([key, count]) => t(`teamsLearning.matrix.tally.${key}`, { count }));
  const passed = t('teamsLearning.matrix.tally.passed', {
    passed: tally.passed,
    total: tally.total,
  });
  return {
    text: t('teamsLearning.matrix.tally.joined', { passed, issues: list(issues) }),
    tone: tally.failed > 0 || tally.didNotRun > 0 ? 'warn' : 'quiet',
  };
}

export function spotOutcomeWord(spot: Pick<MatrixSpot, 'outcome'>, t: TFunction): string {
  return t(`teamsLearning.matrix.table.outcome.${spot.outcome}`);
}

/** A spot as a screen reader hears it: 「Mac，單元測試：沒過，是舊的結果」. */
export function spotLabel(spot: MatrixSpot, name: string, t: TFunction): string {
  return t(
    spot.isStale ? 'teamsLearning.matrix.table.spotStale' : 'teamsLearning.matrix.table.spot',
    {
      platform: platformName(spot.platform),
      check: name,
      outcome: spotOutcomeWord(spot, t),
    },
  );
}

/** A check by the name the project's list gives it, else its id. */
export function checkNamer(checks: readonly TeamCheckDef[] | undefined): (id: string) => string {
  return (id) => checks?.find((check) => check.id === id)?.name?.trim() || id;
}

/** Why the matrix was not saved, naming the cell at fault the way the editor shows it. */
export function matrixRefusalWords(
  refusal: MatrixRefusal,
  checks: readonly TeamCheckDef[],
  t: TFunction,
): string {
  const cell = refusal.cell;
  const name = cell ? checkNamer(checks)(cell.check) : '';
  const own: WorkPlatform | undefined = checks.find((check) => check.id === cell?.check)?.platform;
  if (refusal.reason === 'other' || (refusal.reason !== 'too_many' && !cell)) {
    return t('teamsLearning.editor.reason.other');
  }
  return t(`teamsLearning.editor.reason.${refusal.reason}`, {
    check: name,
    platform: cell ? platformName(cell.platform) : '',
    own: own ? platformName(own) : '',
  });
}
