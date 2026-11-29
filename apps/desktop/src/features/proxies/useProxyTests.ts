import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { checkProxy } from '@/ipc/proxyChecks';
import type { ProxyServer } from '@/ipc/types';

/**
 * Runs the test the person asks for, one proxy or all of them. A proxy that fails is a
 * result shown on its row; only a failure to ask at all becomes a notice.
 */
export function useProxyTests() {
  const client = useDaemon();
  const queries = useQueryClient();
  const showError = useErrorToast();
  const [isTestingAll, setTestingAll] = useState(false);

  const test = (proxy: ProxyServer) => {
    checkProxy(client, queries, proxy.id).catch((error: unknown) => showError(error));
  };

  const testAll = async (proxies: readonly ProxyServer[]) => {
    setTestingAll(true);
    const results = await Promise.allSettled(
      proxies.map((proxy) => checkProxy(client, queries, proxy.id)),
    );
    setTestingAll(false);
    const refused = results.find((result) => result.status === 'rejected');
    if (refused) showError(refused.reason);
  };

  return { test, testAll, isTestingAll };
}
