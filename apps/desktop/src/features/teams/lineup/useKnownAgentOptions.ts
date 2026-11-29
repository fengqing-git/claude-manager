import { useQueries } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { AgentOptions, HostAgent } from '@/ipc/types';

/**
 * What these agents said they offer, as far as it was already read (a member's popover asks):
 * the cards name an agent's models in its own words without starting the program to ask.
 */
export function useKnownAgentOptions(agents: readonly HostAgent[]): Map<string, AgentOptions> {
  const client = useDaemon();
  const results = useQueries({
    queries: agents.map((agent) => ({
      queryKey: queryKeys.agentOptions(agent.kind, agent.program),
      queryFn: () =>
        client.call('team.agentOptions', {
          kind: agent.kind,
          program: agent.program,
          refresh: false,
        }),
      enabled: false,
      staleTime: 5 * 60_000,
    })),
  });
  const known = new Map<string, AgentOptions>();
  agents.forEach((agent, index) => {
    const data = results[index]?.data;
    if (data) known.set(agent.id, data);
  });
  return known;
}
