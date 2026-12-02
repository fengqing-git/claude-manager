import type { TFunction } from 'i18next';
import type { AgentCli, HostAgentKind } from '@/ipc/types';

/** What an agent is: a kind Claude Manager has an adapter for, or a CLI from its catalog. */
export interface AgentIdentity {
  kind: HostAgentKind;
  cli?: AgentCli | null;
}

/** 「Codex」「Gemini CLI」, or a catalog CLI's own name such as 「OpenCode」. */
export function kindLabel(agent: AgentIdentity, t: TFunction): string {
  return agent.kind === 'cli' && agent.cli
    ? agent.cli.name
    : t(`crewLineup.agentKind.${agent.kind}`);
}

/** The letter on a catalog CLI's tile: the first letter or digit of its name. */
export function monogram(name: string): string {
  const first = Array.from(name).find((character) => /[\p{L}\p{N}]/u.test(character));
  return (first ?? '·').toLocaleUpperCase();
}
