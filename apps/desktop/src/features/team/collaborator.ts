import { useHostAgents, useInstances } from '@/ipc/queries';
import type { HostAgent, InstanceId, InstanceView, TeamJob } from '@/ipc/types';
import { findAccount } from './accountReference';

/** Who does a task: an account's Claude in its Linux, or an agent on this computer. */
export type Collaborator =
  | { kind: 'account'; key: string; name: string; view: InstanceView }
  | { kind: 'agent'; key: string; name: string; agent: HostAgent | undefined }
  /** Gone since: only the name the task kept is left. */
  | { kind: 'unknown'; key: string; name: string };

const AGENT_PREFIX = 'agent:';

/** One key for either kind, for filters and counts. */
export function collaboratorKey(job: Pick<TeamJob, 'helper' | 'agent'>): string {
  return job.helper ?? `${AGENT_PREFIX}${job.agent ?? ''}`;
}

export function isAgentKey(key: string): boolean {
  return key.startsWith(AGENT_PREFIX);
}

export function agentKey(id: string): string {
  return `${AGENT_PREFIX}${id}`;
}

export function collaboratorOf(
  job: Pick<TeamJob, 'helper' | 'agent' | 'helperName'>,
  instances: readonly InstanceView[] | undefined,
  agents: readonly HostAgent[] | undefined,
): Collaborator {
  const key = collaboratorKey(job);
  if (job.helper) {
    const view = instances?.find((candidate) => candidate.instance.id === job.helper);
    return view
      ? { kind: 'account', key, name: view.instance.name, view }
      : { kind: 'unknown', key, name: job.helperName };
  }
  if (job.agent) {
    const agent = agents?.find((candidate) => candidate.id === job.agent);
    return { kind: 'agent', key, name: agent?.name ?? job.helperName, agent };
  }
  return { kind: 'unknown', key, name: job.helperName };
}

/** The collaborator a delegate call names before its task exists: an account or an agent. */
export function collaboratorNamed(
  reference: string,
  instances: readonly InstanceView[] | undefined,
  agents: readonly HostAgent[] | undefined,
): Collaborator {
  const view = findAccount(instances ?? [], reference);
  if (view) return { kind: 'account', key: view.instance.id, name: view.instance.name, view };
  const lower = reference.trim().toLocaleLowerCase();
  const agent = agents?.find(
    (candidate) => candidate.id === reference || candidate.name.toLocaleLowerCase() === lower,
  );
  if (agent) return { kind: 'agent', key: agentKey(agent.id), name: agent.name, agent };
  return { kind: 'unknown', key: reference, name: reference };
}

/** The account whose errors and files a task's actions concern: its helper, else its leader. */
export function accountOf(job: Pick<TeamJob, 'helper' | 'leader'>): InstanceId {
  return job.helper ?? job.leader;
}

export function useCollaborator(job: Pick<TeamJob, 'helper' | 'agent' | 'helperName'>) {
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  return collaboratorOf(job, instances, agents);
}
