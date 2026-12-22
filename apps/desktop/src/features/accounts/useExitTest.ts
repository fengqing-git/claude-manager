import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useState } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { checkProxy } from '@/ipc/proxyChecks';
import { useProxyReport } from '@/ipc/queries';
import type { ProxyId } from '@/ipc/types';
import { environmentForNewAccount } from './proxyRegion';

/** Past this, a slow proxy holds nothing up; what its test finds later still counts. */
export const EXIT_TEST_LIMIT_MS = 20_000;

/**
 * Tests a proxy whose exit's place is not known yet, or not well enough to tell its time zone,
 * once while the caller is shown. True until that test is over, whatever it found; the result
 * is the proxy's report.
 */
export function useExitTest(proxyId: ProxyId | null, isWanted: boolean): boolean {
  const client = useDaemon();
  const queries = useQueryClient();
  const isKnown = environmentForNewAccount(useProxyReport(proxyId)).gap === null;
  const [tested, setTested] = useState<ReadonlySet<ProxyId>>(new Set());
  const target = isWanted && proxyId && !isKnown && !tested.has(proxyId) ? proxyId : null;

  useEffect(() => {
    if (!target) return;
    const finish = () => setTested((done) => new Set(done).add(target));
    const limit = window.setTimeout(finish, EXIT_TEST_LIMIT_MS);
    // Not asked for by the person: why it failed shows where proxies are tested.
    checkProxy(client, queries, target, 'proxy.recheck')
      .catch(() => null)
      .finally(finish);
    return () => window.clearTimeout(limit);
  }, [client, queries, target]);

  return target !== null;
}
