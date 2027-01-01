import { useQuery } from '@tanstack/react-query';
import { chatCalls } from '@/ipc/chat';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useSystemStatus } from '@/ipc/queries';
import type { Capability } from '@/ipc/types';
import { CONTRACT_PROTOCOL, DESKTOP_CAPABILITIES } from './chatContract';

/**
 * Whether the background service says it can do that; not until it said so, nor with one that
 * never does. Everybody who asks goes by the same answer, so that all of it is known at once.
 */
export function useChatCapability(capability: Capability): boolean {
  const client = useDaemon();
  // What it can do changes only with its version, as after an update of the app.
  const version = useSystemStatus().data?.daemonVersion;
  const { data } = useQuery({
    queryKey: ['chatCapabilities', version],
    queryFn: async () => {
      const { capabilities } = await chatCalls(client).hello({
        protocol: CONTRACT_PROTOCOL,
        capabilities: [...DESKTOP_CAPABILITIES],
      });
      return capabilities;
    },
    enabled: version !== undefined,
  });
  return data?.includes(capability) ?? false;
}
