import type { TFunction } from 'i18next';
import { useId, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { ToolItem } from '@/features/claudeChat/chatModel';
import { knownRefusal, refusalWords } from '@/features/claudeChat/team/refusal';
import { useTeamJobs } from '@/ipc/queries';
import type { Team } from '@/ipc/types';
import { isPlaceable } from '../dispatch/PlaceMenu';
import { useOpenCards } from '../dispatch/useOpenCards';
import { planOf } from '../model/plan';
import { jobsOfTeam } from '../model/teamJobs';
import styles from './PlanCard.module.css';
import { PlanMilestones } from './PlanMilestones';
import { type PlanRowContext, PlanRows } from './PlanRow';
import { COUNT_ORDER, planCounts, planGroups, planTasks } from './planRows';

/**
 * The 派工計畫 a `create_tasks` call of 監工 made, as a flow down one line: each task with its
 * role, where it stands and who does it, grouped by milestone when 監工 named any. A task opens
 * its sheet, a face that member's live view.
 */
export function PlanCard({
  tool,
  team,
  isNew = false,
}: {
  tool: ToolItem;
  team: Team;
  /** 監工 made it just now: it comes in gently. */
  isNew?: boolean;
}) {
  const { t } = useTranslation();
  const titleId = useId();
  const { data: jobs } = useTeamJobs();
  const open = useOpenCards(team.id);
  const titles = useMemo(
    () => new Map(jobsOfTeam(jobs, team.id).map((job) => [job.id, job.title])),
    [jobs, team.id],
  );
  // A call refused (or stopped) handed nothing out: its tasks were never made.
  const isRefused = tool.state === 'error' || tool.state === 'stopped';
  const plan = planOf(tool.input, isRefused ? '' : tool.output, jobs);
  if (!plan) return null;
  const tasks = planTasks(plan);
  const counts = planCounts(tasks, open);
  const groups = planGroups(tasks);
  const context: PlanRowContext = {
    tasks,
    team,
    open,
    isRefused,
    // Rows that can be moved carry 安排 at their end; the others keep its place, so chips line up.
    hasPlaceColumn: tasks.some((task) => task.job !== null && isPlaceable(task.job, team)),
    titleOf: (id) => titles.get(id),
  };
  const summary = isRefused
    ? t('teamsDispatch.plan.refused')
    : COUNT_ORDER.filter((key) => counts[key] > 0)
        .map((key) => t(`teams.talk.plan.${key}`, { count: counts[key] }))
        .join(' · ');
  return (
    <section
      className={styles.plan}
      aria-labelledby={titleId}
      data-item-id={tool.id}
      data-arrived={isNew || undefined}
    >
      <div className={styles.head}>
        <h3 id={titleId} className={styles.title}>
          {t('teams.plan.title')}
        </h3>
        <span className={styles.count}>{t('teams.talk.plan.tasks', { count: tasks.length })}</span>
        {summary && (
          <span className={styles.summary} data-refused={isRefused || undefined}>
            {summary}
          </span>
        )}
      </div>
      {tool.state === 'error' && <p className={styles.refusal}>{planRefusal(tool.output, t)}</p>}
      {groups ? (
        <PlanMilestones groups={groups} context={context} />
      ) : (
        <PlanRows rows={tasks} context={context} />
      )}
    </section>
  );
}

/**
 * Why `create_tasks` handed nothing out, in the app's words: what the chat already knows how to
 * say, else dispatch's own refusals, else that 監工 will adjust and try again.
 */
function planRefusal(output: string, t: TFunction): string {
  const words = refusalWords(output);
  const known = knownRefusal('create_tasks', '', words, t);
  if (known) return known;
  if (/should do yourself/i.test(words)) return t('teamsDispatch.plan.refusedSelfFirst');
  if (/give the task a kind|name its role/i.test(words)) {
    return t('teamsDispatch.plan.refusedNoKind');
  }
  return t('teamsDispatch.plan.refusedGeneric');
}
