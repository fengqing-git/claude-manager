import { useEffect, useRef } from 'react';
import { getUiPreferences, setUiPreferences, withAccount } from '@/app/uiPreferences';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstances } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';

function forgetRecord(id: InstanceId): void {
  setUiPreferences({
    followProxyRegion: withAccount(getUiPreferences().followProxyRegion, id, undefined),
  });
}

/**
 * Older versions kept here, in the window, which accounts follow their proxy. The background
 * service keeps it now: it hears once about each account it does not know, and the record goes
 * once the account itself says it. An account that starts meanwhile waits a few seconds for this.
 */
export function useCarryProxyFollowing(): void {
  const client = useDaemon();
  const { data: instances } = useInstances();
  const told = useRef(new Set<InstanceId>());

  useEffect(() => {
    const records = getUiPreferences().followProxyRegion;
    for (const { instance } of instances ?? []) {
      const { id } = instance;
      const followProxyRegion = records[id];
      if (followProxyRegion === undefined) continue;
      if (instance.followProxyRegion !== undefined) {
        forgetRecord(id);
        continue;
      }
      if (told.current.has(id)) continue;
      told.current.add(id);
      client
        .call('instance.update', { id, patch: { followProxyRegion } })
        // Not heard, as when the connection broke: said again with the next list of accounts.
        .catch(() => told.current.delete(id));
    }
  }, [client, instances]);
}
