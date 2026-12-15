import { useQueryClient } from '@tanstack/react-query';
import { useCallback, useRef, useState } from 'react';
import { type PresenceState, presenceProblem } from '@/features/phoneRemote/presence';
import { pluginKeys } from '@/features/plugins/installed/usePlugins';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, DevStatus } from '@/ipc/types';
import { devKeys } from './devKeys';

/**
 * The developer mode switch. Turning it on waits for the system's verification, whose answer
 * shows as a note under the switch; any other refusal, such as a computer with nothing to
 * verify with, stays in place as an error. Turning it off asks nothing.
 */
export function useDevModeSwitch() {
  const client = useDaemon();
  const cache = useQueryClient();
  const [presence, setPresence] = useState<PresenceState | null>(null);
  const [error, setError] = useState<ApiError | null>(null);
  const [isTurningOff, setTurningOff] = useState(false);
  const isAsking = useRef(false);

  const change = useCallback(
    async (enabled: boolean) => {
      if (isAsking.current) return;
      isAsking.current = true;
      setError(null);
      setPresence(enabled ? { kind: 'waiting' } : null);
      setTurningOff(!enabled);
      try {
        const status = await client.call('plugin.devSetEnabled', { enabled });
        cache.setQueryData<DevStatus>(devKeys.status, status);
        setPresence(null);
      } catch (caught) {
        const apiError = toApiError(caught);
        const problem = enabled ? presenceProblem(apiError) : null;
        setPresence(problem);
        setError(problem ? null : apiError);
      } finally {
        isAsking.current = false;
        setTurningOff(false);
        void cache.invalidateQueries({ queryKey: pluginKeys.list, exact: true });
      }
    },
    [client, cache],
  );

  return {
    presence,
    error,
    isWaiting: presence?.kind === 'waiting' || isTurningOff,
    change,
    dismissError: useCallback(() => setError(null), []),
  };
}
