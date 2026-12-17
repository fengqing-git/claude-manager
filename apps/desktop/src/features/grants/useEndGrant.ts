import { useEffect, useRef, useState } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useConnection, useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { PluginGrant } from '@/ipc/types';

/**
 * 「斷開」: the session ends at once, without asking again. Pressed while the connection to the
 * background service is down, it is sent as soon as that is back, for as long as the session is
 * still there.
 */
export function useEndGrant(grant: PluginGrant | null): { isEnding: boolean; end: () => void } {
  const client = useDaemon();
  const { connection } = useConnection();
  const showError = useErrorToast();
  const [ending, setEnding] = useState<string | null>(null);
  const sent = useRef(false);
  const isEnding = grant !== null && grant.id === ending;
  const isConnected = connection === 'connected';

  useEffect(() => {
    if (!isEnding || !isConnected || ending === null || sent.current) return;
    sent.current = true;
    client
      .call('plugin.grantEnd', { grant: ending })
      .catch((error: unknown) => {
        if (toApiError(error).code === 'disconnected') return;
        setEnding(null);
        showError(error);
      })
      .finally(() => {
        sent.current = false;
      });
  }, [client, ending, isConnected, isEnding, showError]);

  return {
    isEnding,
    end: () => {
      if (grant) setEnding(grant.id);
    },
  };
}
