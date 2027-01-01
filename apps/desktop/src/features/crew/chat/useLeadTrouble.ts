import { useCrewProjects } from '@/ipc/crewQueries';
import type { CrewGoal, CrewMember, CrewProject } from '@/ipc/types';
import { type SignInReading, type SignInTrouble, troubleBy } from '../model/signIns';
import { workerKey } from '../model/workers';
import { useSignInOf } from '../useWorkers';

type Waits = Pick<CrewGoal, 'project' | 'waiting'>;

/** The card of whom a goal waits for, as its lead. */
export function leadCardOf(
  { project, waiting }: Waits,
  projects: readonly CrewProject[] | undefined,
): CrewMember | undefined {
  const worker = waiting?.worker?.worker;
  if (!worker) return undefined;
  return projects
    ?.find((each) => each.id === project)
    ?.members.find((each) => each.isLead && workerKey(each.worker) === workerKey(worker));
}

/** What the sign-in of whom a goal waits for says. */
export function useLeadSignIn(): (goal: Waits) => SignInReading {
  const { data: projects } = useCrewProjects();
  const signInOf = useSignInOf();
  return (goal) => {
    const worker = goal.waiting?.worker?.worker;
    if (!worker) return {};
    const reading = signInOf(worker, leadCardOf(goal, projects)?.engine);
    return { ...reading, trouble: troubleBy(reading.trouble, goal.waiting?.detail) };
  };
}

/** What that comes to, where it is not one that ended. */
export function useLeadTrouble(): (goal: Waits) => SignInTrouble | undefined {
  const signInOf = useLeadSignIn();
  return (goal) => signInOf(goal).trouble;
}
