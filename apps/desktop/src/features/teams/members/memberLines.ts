import type { TFunction } from 'i18next';
import type { Team, TeamGoal, TeamJob, TeamWorkerView } from '@/ipc/types';
import { isEnded, isRunning } from '../model/teamJobs';
import { jobWorkerKey, workerKey, workerTone } from '../model/workers';
import { LEAD_ROLE, roleName } from '../roles/roleName';
import { stateWord } from '../words';

/** The member's tasks in this team: those under way first, then those given to it and waiting. */
export function memberJobs(view: TeamWorkerView, team: Team, jobs: readonly TeamJob[]): TeamJob[] {
  const key = workerKey(view.worker);
  return jobs
    .filter(
      (job) => job.place?.team === team.id && jobWorkerKey(job) === key && !isEnded(job.state),
    )
    .sort((first, second) => Number(isRunning(second.state)) - Number(isRunning(first.state)));
}

export function endedJobs(view: TeamWorkerView, team: Team, jobs: readonly TeamJob[]): TeamJob[] {
  const key = workerKey(view.worker);
  return jobs
    .filter((job) => job.place?.team === team.id && jobWorkerKey(job) === key && isEnded(job.state))
    .sort((first, second) => second.updatedAt.localeCompare(first.updatedAt));
}

export type LineTone = 'quiet' | 'warn' | 'danger';

/**
 * This team's goals whose main conversation the member runs now, as the daemon lists them
 * (`leading`). A daemon from before that field names no goal's folder either; for it they are
 * the running goals whose lead the member is.
 */
export function goalsLedBy(view: TeamWorkerView, goals: readonly TeamGoal[]): TeamGoal[] {
  const knowsLeading =
    view.leading !== undefined || goals.some((goal) => goal.folder !== undefined);
  if (knowsLeading) {
    const led = new Set((view.leading ?? []).map((ref) => `${ref.team}/${ref.goal}`));
    return goals.filter((goal) => !goal.isArchived && led.has(`${goal.team}/${goal.id}`));
  }
  const key = workerKey(view.worker);
  const named = new Set(view.goals ?? []);
  return goals.filter(
    (goal) =>
      !goal.isArchived &&
      (named.has(goal.id) ||
        ((goal.state === 'running' || goal.state === 'starting') &&
          goal.lead !== undefined &&
          workerKey(goal.lead.worker) === key)),
  );
}

/** Whether the member runs one of this team's main conversations now. */
export function leadsHere(view: TeamWorkerView, goals: readonly TeamGoal[]): boolean {
  return goalsLedBy(view, goals).length > 0;
}

/**
 * Under a member's name: what it does in each of its roles here, or why it does nothing now
 * (「暫停 · 18:40 恢復續做」).
 */
export function memberLine(
  view: TeamWorkerView,
  team: Team,
  jobs: readonly TeamJob[],
  goals: readonly TeamGoal[],
  standing: (job: TeamJob) => string,
  clock: (at: string) => string,
  t: TFunction,
): { text: string; tone: LineTone } {
  const tone = workerTone(view.state);
  if (tone === 'waiting' || tone === 'problem') {
    const word = stateWord(view.state, t);
    return {
      text: view.until ? t('teams.members.until', { state: word, time: clock(view.until) }) : word,
      tone: tone === 'problem' ? 'danger' : 'warn',
    };
  }
  const mine = view.assignments.filter((one) => one.team === team.id);
  const led = goalsLedBy(view, goals);
  const parts: string[] = [];
  for (const assignment of mine) {
    const role = team.roles.find((one) => one.id === assignment.role);
    if (!role) continue;
    const name = roleName(role, t);
    if (assignment.role === LEAD_ROLE) {
      // Which goals it leads: one by its title, more by how many.
      const [only] = led;
      if (led.length === 1 && only) {
        parts.push(t('teams.members.leadingOne', { role: name, title: only.title }));
      } else if (led.length > 1) {
        parts.push(t('teams.members.leadingMany', { role: name, count: led.length }));
      }
      continue;
    }
    const job = jobs.find(
      (one) =>
        one.place?.role === assignment.role &&
        jobWorkerKey(one) === workerKey(view.worker) &&
        !isEnded(one.state),
    );
    if (job) parts.push(t('teams.members.doing', { role: name, what: standing(job) }));
  }
  if (parts.length > 0) return { text: parts.join(t('teams.members.joiner')), tone: 'quiet' };
  const first = mine.find((one) => one.role !== LEAD_ROLE) ?? mine[0];
  const role = team.roles.find((one) => one.id === first?.role);
  return {
    text: t('teams.members.free', { role: role ? roleName(role, t) : '' }),
    tone: 'quiet',
  };
}
