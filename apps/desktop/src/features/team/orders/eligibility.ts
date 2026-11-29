import type { TFunction } from 'i18next';
import type { HostAgent, HostAgentKind, InstanceView, TeamWorkerKind } from '@/ipc/types';
import { kindLabel } from '../agentKind';
import { agentKey, type Collaborator } from '../collaborator';
import { ACCOUNT_KIND, type Eligible } from './orderModel';

/** One entry of a task's eligibility: someone in particular, or anyone of a kind. */
export type EligibleEntry =
  | { type: 'who'; key: string; name: string; collaborator: Collaborator }
  | { type: 'kind'; key: TeamWorkerKind; name: string };

/** The kinds a task can name: any helper account, then each kind of agent the account has. */
export function kindsOffered(hasAccounts: boolean, agents: readonly HostAgent[]): TeamWorkerKind[] {
  const kinds = new Set<TeamWorkerKind>(agents.map((agent) => agent.kind as TeamWorkerKind));
  kinds.delete('custom');
  return [...(hasAccounts ? [ACCOUNT_KIND] : []), ...kinds];
}

export function kindEntry(kind: TeamWorkerKind, t: TFunction): EligibleEntry {
  return {
    type: 'kind',
    key: kind,
    name:
      kind === ACCOUNT_KIND
        ? t('teamOrders.row.kindAccounts')
        : t('teamOrders.row.kindAgent', { kind: kindLabel({ kind: kind as HostAgentKind }, t) }),
  };
}

/** Everyone and every kind a task names, accounts first, as faces with names. */
export function eligibleEntries(
  eligibility: Eligible,
  instances: readonly InstanceView[] | undefined,
  agents: readonly HostAgent[] | undefined,
  t: TFunction,
): EligibleEntry[] {
  const accounts = eligibility.accounts.map((id): EligibleEntry => {
    const view = instances?.find((candidate) => candidate.instance.id === id);
    const collaborator: Collaborator = view
      ? { kind: 'account', key: id, name: view.instance.name, view }
      : { kind: 'unknown', key: id, name: id };
    return { type: 'who', key: id, name: collaborator.name, collaborator };
  });
  const named = eligibility.agents.map((id): EligibleEntry => {
    const agent = agents?.find((candidate) => candidate.id === id);
    const key = agentKey(id);
    const name = agent?.name ?? id;
    return { type: 'who', key, name, collaborator: { kind: 'agent', key, name, agent } };
  });
  const kinds = eligibility.kinds.map((kind) => kindEntry(kind, t));
  return [...accounts, ...named, ...kinds];
}
