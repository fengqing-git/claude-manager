import { Clock } from 'lucide-react';
import { Trans, useTranslation } from 'react-i18next';
import { useTeamGoalMatrices } from '@/ipc/teamsQueries';
import type { CostPreference, CrossReview, Team } from '@/ipc/types';
import { policyOf } from '../dispatch/defaults';
import { useQueuedTeamChange } from '../settings/teamMutations';
import { BudgetSentences, type SetPolicy } from './BudgetSentences';
import { FixedChip, type PickOption, SentencePick } from './SentencePick';
import styles from './TeamFile.module.css';

const COSTS: readonly CostPreference[] = ['saving', 'balanced', 'quality'];
const REVIEWS: readonly CrossReview[] = ['risky_or_large', 'all', 'off'];
const LEAD_MINUTES: readonly number[] = [5, 10, 15, 20, 30, 45, 60];
const CAPS: readonly number[] = [1, 2, 3, 4, 5, 6, 8, 10, 12, 16, 20, 24, 32];
const FREE = 'free';

const COST_SENTENCE: Readonly<Record<CostPreference, string>> = {
  saving: 'teamsDispatch.policy.costSaving',
  balanced: 'teamsDispatch.policy.costBalanced',
  quality: 'teamsDispatch.policy.costQuality',
};

/** A list of numbers with the one in use, if the daemon holds one the list leaves out. */
function withCurrent(list: readonly number[], current: number | undefined): number[] {
  return current === undefined || list.includes(current)
    ? [...list]
    : [...list, current].sort((first, second) => first - second);
}

/** A choice that waits for a later update of Claude Manager to take effect. */
function LaterChip() {
  const { t } = useTranslation();
  return (
    <span className={styles.fixed} data-later="">
      <Clock aria-hidden="true" />
      {t('teamsDispatch.policy.later')}
    </span>
  );
}

/**
 * 調度, as sentences: how Claude Manager picks who does a task — cost against quality, borrowing
 * from other roles, a second engine's review (later), the small work 監工 may do itself, how
 * many tasks the team runs at once, and its budgets (phase 3, from a daemon that keeps them).
 * A daemon older than dispatch shows the defaults, fixed.
 */
export function DispatchPart({ team }: { team: Team }) {
  const { t } = useTranslation();
  const queue = useQueuedTeamChange();
  const policy = policyOf(team);
  const isOlder = team.dispatch === undefined;
  // Budgets came with acceptance matrices: a daemon without those keeps no budget either.
  const { data: matrices } = useTeamGoalMatrices(team.id);
  const set: SetPolicy = (patch, onError) =>
    void queue(
      'teams.setDispatchPolicy',
      team.id,
      (latest) => ({ team: latest.id, ...patch }),
      onError,
    );

  const cost = (
    <SentencePick
      label={t('teamsDispatch.policy.costLabel')}
      value={policy.cost}
      isDisabled={isOlder}
      options={COSTS.map((id) => ({ id, label: t(`teamsDispatch.policy.cost.${id}`) }))}
      onChange={(value) => set({ cost: value })}
    />
  );
  const borrow = (
    <SentencePick
      label={t('teamsDispatch.policy.borrowLabel')}
      value={policy.allowBorrowing ? 'on' : 'off'}
      isDisabled={isOlder}
      options={[
        { id: 'on', label: t('teamsDispatch.policy.borrowOn') },
        { id: 'off', label: t('teamsDispatch.policy.borrowOff') },
      ]}
      onChange={(value) => set({ allowBorrowing: value === 'on' })}
    />
  );
  const review = (
    <SentencePick
      label={t('teamsDispatch.policy.reviewLabel')}
      value={policy.crossReview}
      isDisabled={isOlder}
      options={REVIEWS.map((id) => ({ id, label: t(`teamsDispatch.policy.review.${id}`) }))}
      onChange={(value) => set({ crossReview: value })}
    />
  );
  const lead = (
    <SentencePick
      label={t('teamsDispatch.policy.leadLabel')}
      value={policy.leadDoesSmall ? 'on' : 'off'}
      isDisabled={isOlder}
      options={[
        { id: 'on', label: t('teamsDispatch.policy.leadOn') },
        { id: 'off', label: t('teamsDispatch.policy.leadOff') },
      ]}
      onChange={(value) => set({ leadDoesSmall: value === 'on' })}
    />
  );
  const minutes = (
    <SentencePick
      label={t('teamsDispatch.policy.leadMinutesLabel')}
      value={policy.leadMaxMinutes}
      isDisabled={isOlder}
      options={withCurrent(LEAD_MINUTES, policy.leadMaxMinutes).map((id) => ({
        id,
        label: t('teamsDispatch.policy.minutes', { count: id }),
      }))}
      onChange={(value) => set({ leadMaxMinutes: value })}
    />
  );
  const capOptions: PickOption<number | typeof FREE>[] = [
    { id: FREE, label: t('teamsDispatch.policy.unlimited') },
    ...withCurrent(CAPS, policy.maxRunning).map((id) => ({
      id,
      label: t('teamsDispatch.policy.count', { count: id }),
    })),
  ];
  const running = (
    <SentencePick<number | typeof FREE>
      label={t('teamsDispatch.policy.runningLabel')}
      value={policy.maxRunning ?? FREE}
      isDisabled={isOlder}
      options={capOptions}
      onChange={(value) => set({ maxRunning: value === FREE ? 0 : value })}
    />
  );

  return (
    <div className={styles.sentences}>
      {isOlder && <p className={styles.dispatchNote}>{t('teamsDispatch.policy.older')}</p>}
      <p className={styles.sentence}>
        <Trans i18nKey={COST_SENTENCE[policy.cost] as never} components={{ pick: cost }} />
      </p>
      <p className={styles.sentence}>
        <Trans
          i18nKey={
            policy.allowBorrowing
              ? 'teamsDispatch.policy.borrowAllowed'
              : 'teamsDispatch.policy.borrowRefused'
          }
          components={{ pick: borrow }}
        />
      </p>
      <p className={styles.sentence}>
        {policy.leadDoesSmall ? (
          <Trans i18nKey="teamsDispatch.policy.leadAllowed" components={{ pick: lead, minutes }} />
        ) : (
          <Trans i18nKey="teamsDispatch.policy.leadRefused" components={{ pick: lead }} />
        )}
      </p>
      <p className={styles.sentence}>
        <Trans
          i18nKey={
            policy.crossReview === 'off'
              ? 'teamsDispatch.policy.reviewOff'
              : 'teamsDispatch.policy.reviewOn'
          }
          components={{ pick: review }}
        />
        <LaterChip />
      </p>
      <p className={styles.sentence}>
        <Trans
          i18nKey={
            policy.maxRunning === undefined
              ? 'teamsDispatch.policy.runningFree'
              : 'teamsDispatch.policy.runningCapped'
          }
          components={{ pick: running }}
        />
      </p>
      {!isOlder && matrices !== null && <BudgetSentences policy={policy} set={set} />}
      <p className={styles.sentence} data-fixed="">
        {t('teamsDispatch.policy.nobody')}
        <FixedChip />
      </p>
    </div>
  );
}
