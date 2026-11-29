import { CircleAlert } from 'lucide-react';
import { useId, useState } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { toApiError } from '@/ipc/errors';
import type { SetTeamDispatchPolicy, TeamDispatchPolicy } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import {
  type BudgetField,
  type BudgetRefusal,
  budgetChoices,
  budgetRefusalOf,
} from '../learning/budget';
import { BudgetPick } from './BudgetPick';
import styles from './TeamFile.module.css';

/** Sends a policy change; `onError` says a refusal where the change was made. */
export type SetPolicy = (
  patch: Omit<SetTeamDispatchPolicy, 'team'>,
  onError?: (error: unknown) => boolean,
) => void;

/**
 * 調度's budgets as two sentences (docs/team-dispatch.md〈預算〉): the hours tasks may work each
 * day, counted from this computer's midnight, and the tasks 監工 may hand out in one goal. A
 * number the daemon will not take is said under its sentence.
 */
export function BudgetSentences({ policy, set }: { policy: TeamDispatchPolicy; set: SetPolicy }) {
  const { t } = useTranslation();
  const format = useFormat();
  const hoursId = useId();
  const tasksId = useId();
  const [refusal, setRefusal] = useState<BudgetRefusal | null>(null);
  const change = (field: BudgetField, value: number) => {
    setRefusal((current) => (current?.field === field ? null : current));
    const patch = field === 'dailyRunHours' ? { dailyRunHours: value } : { goalMaxTasks: value };
    set(patch, (error) => {
      const refused = budgetRefusalOf(toApiError(error));
      if (!refused) return false;
      setRefusal(refused);
      return true;
    });
  };
  const wrong = (field: BudgetField) => {
    if (refusal?.field !== field) return null;
    if (refusal.limit === null) return t('teamsLearning.budget.range');
    return field === 'dailyRunHours'
      ? t('teamsLearning.budget.hoursRange', { limit: format.number(refusal.limit) })
      : t('teamsLearning.budget.tasksRange', { limit: format.number(refusal.limit) });
  };
  const hours = (
    <BudgetPick
      label={t('teamsLearning.budget.hoursLabel')}
      value={policy.dailyRunHours}
      choices={budgetChoices('dailyRunHours', policy.dailyRunHours)}
      word={(count) => t('teamsLearning.budget.hours', { count })}
      onChange={(value) => change('dailyRunHours', value)}
    />
  );
  const tasks = (
    <BudgetPick
      label={t('teamsLearning.budget.tasksLabel')}
      value={policy.goalMaxTasks}
      choices={budgetChoices('goalMaxTasks', policy.goalMaxTasks)}
      word={(count) => t('teamsDispatch.policy.count', { count })}
      onChange={(value) => change('goalMaxTasks', value)}
    />
  );
  const hoursWrong = wrong('dailyRunHours');
  const tasksWrong = wrong('goalMaxTasks');
  return (
    <div className={styles.budgets}>
      <p
        className={styles.sentence}
        data-budget="hours"
        data-invalid={hoursWrong ? '' : undefined}
        aria-describedby={hoursWrong ? hoursId : undefined}
      >
        <Trans
          i18nKey={
            policy.dailyRunHours === undefined
              ? 'teamsLearning.budget.hoursFree'
              : 'teamsLearning.budget.hoursCapped'
          }
          components={{ pick: hours }}
        />
      </p>
      {hoursWrong && (
        <p id={hoursId} className={styles.sentenceWrong} role="alert">
          <CircleAlert aria-hidden="true" />
          {hoursWrong}
        </p>
      )}
      <p
        className={styles.sentence}
        data-budget="tasks"
        data-invalid={tasksWrong ? '' : undefined}
        aria-describedby={tasksWrong ? tasksId : undefined}
      >
        <Trans
          i18nKey={
            policy.goalMaxTasks === undefined
              ? 'teamsLearning.budget.tasksFree'
              : 'teamsLearning.budget.tasksCapped'
          }
          components={{ pick: tasks }}
        />
      </p>
      {tasksWrong && (
        <p id={tasksId} className={styles.sentenceWrong} role="alert">
          <CircleAlert aria-hidden="true" />
          {tasksWrong}
        </p>
      )}
    </div>
  );
}
