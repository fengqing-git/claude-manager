import { environmentForProxy, followsProxy } from '@/features/accounts/proxyRegion';
import { toApiError } from '../errors';
import type { ApiError } from '../types';
import type { MockInstance } from './fixtures';
import { checkProxy } from './proxyChecks';
import type { MockRuntime } from './runtime';

/** About how long the daemon takes to hear where a proxy comes out. */
const LOOK_MILLISECONDS = 600;

/**
 * Looks where the account's proxy comes out and gives an account that follows it the time zone
 * and language of that place. Failures are thrown like the daemon's.
 */
function settleRegion(runtime: MockRuntime, entry: MockInstance, proxyId: string): void {
  const check = checkProxy(runtime, proxyId);
  if (!followsProxy(entry.instance)) return;
  if (!check.country) {
    const { name } = runtime.findUsableProxy(proxyId).proxy;
    runtime.fail('proxy_location_unknown', 'nothing could tell where the proxy comes out', {
      proxy: name,
    });
  }
  const report = { ...check, state: 'healthy' as const, checkedAt: null, error: null };
  const environment = environmentForProxy(runtime.view(entry), report);
  // One from an older version that never said keeps its language: nobody asked for another.
  if (entry.instance.followProxyRegion === undefined) {
    environment.locale = entry.instance.environment.locale;
    entry.timezoneBefore ??= entry.instance.environment.timezone;
  }
  entry.instance = { ...entry.instance, environment, isTimezoneSettled: true };
  runtime.instanceChanged(entry);
}

/** The gate of a start: no account gets through with a time zone its proxy did not confirm. */
export function regionGate(
  runtime: MockRuntime,
  entry: MockInstance,
  proxyId: string,
): ApiError | null {
  try {
    settleRegion(runtime, entry, proxyId);
    return null;
  } catch (error) {
    const failure = toApiError(error);
    const isConfirmed = entry.instance.isTimezoneSettled;
    return failure.code === 'proxy_location_unknown' && isConfirmed ? null : failure;
  }
}

/** Follows on its own a moment later, as after a change of proxy; a failure is not told. */
export function lookAgain(runtime: MockRuntime, entry: MockInstance): void {
  runtime.schedule(LOOK_MILLISECONDS, () => {
    const { proxyId } = entry.instance;
    if (proxyId) regionGate(runtime, entry, proxyId);
  });
}
