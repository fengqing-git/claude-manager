import { Trans, useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useTeamIntegrations } from '@/ipc/teamsQueries';
import type { Team, TeamsReviewPolicy } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { checkEditorKind } from '../settings/projects/checkListModel';
import {
  digestChoices,
  digestTaskChoices,
  MAX_CHECK_ROUNDS,
  projectOf,
  useSetWakePolicy,
  useTeamChecks,
  useWakePolicy,
} from '../settings/projects/checksAdapter';
import { CheckList, CheckListSafety } from './CheckList';
import { FolderCheck } from './FolderCheck';
import { FixedChip, SentencePick } from './SentencePick';
import styles from './TeamFile.module.css';

const MINUTE = 60_000;

/** When 監工 hears of reviews, as sentences with their picks. */
function WakeSentences({
  policy,
  onChange,
}: {
  policy: TeamsReviewPolicy;
  onChange: (
    change: Partial<Pick<TeamsReviewPolicy, 'checkRounds' | 'digestMinutes' | 'digestTasks'>>,
  ) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const rounds = Array.from({ length: MAX_CHECK_ROUNDS }, (_, index) => index + 1);
  const minutes = (
    <SentencePick
      label={t('teamsSettings.file.wake.minutesLabel')}
      value={policy.digestMinutes}
      options={digestChoices(policy.digestMinutes).map((value) => ({
        id: value,
        label: value === 0 ? t('teamsSettings.file.wake.now') : format.duration(value * MINUTE),
      }))}
      onChange={(digestMinutes) => onChange({ digestMinutes })}
    />
  );
  const tasks = (
    <SentencePick
      label={t('teamsSettings.file.wake.tasksLabel')}
      value={policy.digestTasks}
      options={digestTaskChoices(policy.digestTasks).map((value) => ({
        id: value,
        label: t('teamsSettings.file.count', { count: value }),
      }))}
      onChange={(digestTasks) => onChange({ digestTasks })}
    />
  );
  const roundsPick = (
    <SentencePick
      label={t('teamsSettings.file.wake.roundsLabel')}
      value={policy.checkRounds}
      options={rounds.map((value) => ({
        id: value,
        label: t('teamsSettings.file.times', { count: value }),
      }))}
      onChange={(checkRounds) => onChange({ checkRounds })}
    />
  );
  return (
    <>
      <p className={styles.sentence}>
        {policy.digestMinutes > 0 ? (
          <Trans i18nKey="teamsSettings.file.wake.digest" components={{ minutes, tasks }} />
        ) : (
          <Trans i18nKey="teamsSettings.file.wake.atOnce" components={{ minutes }} />
        )}
      </p>
      <p className={styles.sentence}>
        <Trans i18nKey="teamsSettings.file.wake.rounds" components={{ rounds: roundsPick }} />
      </p>
    </>
  );
}

/** A sentence still being read: a quiet line at a sentence's height. */
function SentenceSkeleton({ width }: { width: number }) {
  return (
    <p className={styles.skelSentence} aria-hidden="true">
      <span className={styles.skelLine} style={{ width: `${width}%` }} />
    </p>
  );
}

/**
 * 驗收與回報: each folder's checks — a list where the daemon keeps lists, the single command for
 * an older one — when 監工 hears of reviews, and its idle rest.
 */
export function ChecksPart({ team }: { team: Team }) {
  const { t } = useTranslation();
  const checks = useTeamChecks(team);
  const integrations = useTeamIntegrations(team.id);
  const editor = checkEditorKind(integrations.data, integrations.isError, checks.data);
  const policy = useWakePolicy(team);
  const setPolicy = useSetWakePolicy(team);
  return (
    <div className={styles.sentences}>
      {team.folders.length === 0 && (
        <p className={styles.sentence} data-fixed="">
          {t('teamsSettings.file.checks.noFolders')}
        </p>
      )}
      {checks.isError && (
        <div className={styles.notice}>
          <ErrorNotice
            error={toApiError(checks.error)}
            title={t('teamsSettings.projects.checksFailed')}
          />
        </div>
      )}
      {(checks.isPending || (checks.data && editor === 'unknown')) &&
        team.folders.map((folder) => <SentenceSkeleton key={folder} width={72} />)}
      {checks.data && editor === 'list' && team.folders.length > 0 && (
        <>
          <CheckListSafety />
          {team.folders.map((folder) => (
            <CheckList
              key={folder}
              team={team}
              folder={folder}
              project={projectOf(checks.data, folder)}
              isOnly={team.folders.length === 1}
            />
          ))}
        </>
      )}
      {checks.data &&
        editor === 'single' &&
        team.folders.map((folder) => (
          <FolderCheck
            key={folder}
            team={team}
            folder={folder}
            project={projectOf(checks.data, folder)}
            isOnly={team.folders.length === 1}
          />
        ))}
      {policy.isError && (
        <div className={styles.notice}>
          <ErrorNotice
            error={toApiError(policy.error)}
            title={t('teamsSettings.projects.wakeFailed')}
          />
        </div>
      )}
      {policy.isPending && (
        <>
          <SentenceSkeleton width={84} />
          <SentenceSkeleton width={52} />
        </>
      )}
      {policy.data && (
        <WakeSentences policy={policy.data} onChange={(change) => setPolicy.mutate(change)} />
      )}
      <p className={styles.sentence} data-fixed="">
        {t('teamsSettings.file.wake.idle')}
        <FixedChip />
      </p>
      {setPolicy.error && (
        <div role="alert" className={styles.notice}>
          <ErrorNotice
            error={toApiError(setPolicy.error)}
            title={t('teamsSettings.projects.wakeRefused')}
          />
        </div>
      )}
    </div>
  );
}
