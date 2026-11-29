import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { TeamMapView } from '@/features/team/map/TeamMapView';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamGoals } from '@/ipc/teamsQueries';
import type { Team } from '@/ipc/types';
import { useTeamName } from '../header/teamName';
import { LoadProblem } from '../LoadProblem';
import { jobsOfTeam } from '../model/teamJobs';
import { useTeamsNav } from '../useTeamsNav';
import styles from './MapTab.module.css';

/** 地圖: the task map of this team's tasks, each goal's conversation with its tasks around it. */
export function MapTab({ team }: { team: Team }) {
  const { t } = useTranslation();
  const { data: jobs, error, refetch } = useTeamJobs();
  const { data: goals } = useTeamGoals(team.id);
  const go = useTeamsNav();
  const name = useTeamName()(team);
  // One map for the team, a goal for each main conversation: a goal whose lead changed stays
  // one goal, whoever handed each of its tasks out.
  const teamJobs = useMemo(() => {
    const sessions = new Map(
      (goals ?? []).flatMap((goal) => (goal.session ? [[goal.id, goal.session] as const] : [])),
    );
    return jobsOfTeam(jobs, team.id).map((job) => ({
      ...job,
      leader: team.id,
      conversation: (job.place?.goal && sessions.get(job.place.goal)) || job.conversation,
    }));
  }, [jobs, goals, team.id]);
  // The map groups tasks by the conversation that handed them out: here, a goal's session.
  const titles = useMemo(
    () =>
      new Map(
        (goals ?? []).flatMap((goal) =>
          goal.session ? [[goal.session.toLowerCase(), goal.title] as const] : [],
        ),
      ),
    [goals],
  );
  if (!jobs && error) {
    return (
      <LoadProblem
        error={error}
        title={t('teams.board.loadFailed')}
        onRetry={() => void refetch()}
      />
    );
  }
  if (!jobs) {
    // The map's empty pane while the tasks are read: no 「沒有任務」 before they came.
    return (
      <div className={styles.map}>
        <div className={styles.waiting} role="status" aria-label={t('teams.board.loading')} />
      </div>
    );
  }
  return (
    <div className={styles.map}>
      <TeamMapView
        jobs={teamJobs}
        centreName={name}
        goalTitles={titles}
        onOpenJob={(job) => go({ job }, { push: true })}
      />
    </div>
  );
}
