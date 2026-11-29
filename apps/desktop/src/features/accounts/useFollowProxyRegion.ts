import { useEffect } from 'react';
import { getUiPreferences, useUiPreferences } from '@/app/uiPreferences';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstances, useProxyReports } from '@/ipc/queries';
import { environmentForProxy } from './proxyRegion';
import { trackProxyRegionUpdate } from './proxyRegionUpdates';

/**
 * Keeps the time zone and language of accounts that follow their proxy in step with where
 * the proxy's exit address is, whenever a test of the proxy (which only the person starts)
 * or a change of proxy tells something new.
 */
export function useFollowProxyRegion(): void {
  const client = useDaemon();
  const { followProxyRegion } = useUiPreferences();
  const { data: instances } = useInstances();
  const reports = useProxyReports();

  useEffect(() => {
    for (const view of instances ?? []) {
      const { id, proxyId, environment } = view.instance;
      if (!followProxyRegion[id] || !getUiPreferences().followProxyRegion[id] || !proxyId) continue;
      const report = reports[proxyId];
      if (!report?.exitIp) continue;
      const { timezone, locale } = environmentForProxy(view, report);
      if (timezone === environment.timezone && locale === environment.locale) continue;
      trackProxyRegionUpdate(
        id,
        client.call('instance.update', { id, patch: { timezone, locale } }),
      );
    }
  }, [client, followProxyRegion, instances, reports]);
}
