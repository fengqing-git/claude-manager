import { useTranslation } from 'react-i18next';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamGoals, useTeamWorkers } from '@/ipc/teamsQueries';
import type { Team } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { type TeamSummary, teamSummary } from '../model/teamJobs';

/** 「5 位成員正在工作 · 2 待驗收 · 1 等額度」, and the counts it is made of. */
export function useSummaryLine(team: Team): { line: string; summary: TeamSummary } {
  const { t } = useTranslation();
  const { data: jobs } = useTeamJobs();
  const { data: goals } = useTeamGoals(team.id);
  const { data: workers } = useTeamWorkers();
  const now = useNow(60_000);
  const summary = teamSummary(team, jobs ?? [], goals, workers, now);
  const parts = [
    summary.working > 0 ? t('teams.summary.working', { count: summary.working }) : null,
    summary.review > 0 ? t('teams.summary.review', { count: summary.review }) : null,
    summary.quotaWait > 0 ? t('teams.summary.quotaWait', { count: summary.quotaWait }) : null,
    summary.legacyAsks > 0 ? t('teams.summary.legacyAsks', { count: summary.legacyAsks }) : null,
  ].filter((part): part is string => part !== null);
  return { line: parts.length > 0 ? parts.join(' · ') : t('teams.summary.idle'), summary };
}
