import { useCallback } from 'react';
import { isActive } from '@/features/accounts/accountStatus';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { useInstances, useSystemStatus } from '@/ipc/queries';

/**
 * The 「診斷資訊」 text: versions and states only, no email addresses, proxy hosts or paths.
 * Copied from Settings and attached to bug reports, which carry the full system check
 * separately and so leave it out here (`withChecks: false`).
 */
export function useDiagnosticsSummary({ withChecks = true } = {}): () => Promise<string> {
  const client = useDaemon();
  const host = useHost();
  const { data: system } = useSystemStatus();
  const { data: instances } = useInstances();
  return useCallback(async () => {
    const checks = withChecks ? await client.call('system.doctor', null).catch(() => []) : [];
    const running = (instances ?? []).filter((view) => isActive(view.status.state)).length;
    return [
      `Claude Manager ${host.appVersion}`,
      system
        ? `daemon ${system.daemonVersion} · protocol ${system.protocol} · ${system.profile} · ${system.runtime}`
        : '',
      `accounts ${instances?.length ?? 0} · running ${running}`,
      ...checks.map((check) => `${check.id}: ${check.status} (${check.outcome})`),
      `ui ${navigator.language} · ${window.devicePixelRatio}x`,
    ]
      .filter(Boolean)
      .join('\n');
  }, [client, host.appVersion, system, instances, withChecks]);
}
