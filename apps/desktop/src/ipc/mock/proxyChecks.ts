import type { DraftProxy, ProxyCheck, ProxyHealth } from '../types';
import type { MockInstance, MockProxy } from './fixtures';
import type { MockRuntime } from './runtime';

const UNKNOWN_EXIT: MockProxy['behavior'] = {
  exitIp: '203.0.113.7',
  country: 'JP',
  latencyMs: 84,
  reachable: true,
};

function jitter(latency: number): number {
  return Math.max(4, Math.round(latency + (Math.random() - 0.5) * latency * 0.2));
}

/** Host names containing "offline" or "unreachable" never answer. */
export function isUnreachableHost(host: string): boolean {
  return /offline|unreachable/i.test(host);
}

/** What a check through a saved proxy finds right now; failures are thrown like the daemon's. */
export function checkProxy(runtime: MockRuntime, proxyId: string): ProxyCheck {
  const entry = runtime.findUsableProxy(proxyId);
  const { behavior, proxy } = entry;
  const isHidden = runtime.state.hiddenProxies.includes(entry);
  if (!behavior.reachable) {
    // A hidden proxy's address stays out of messages, as the daemon keeps it out.
    const target = isHidden ? 'the proxy' : proxy.host;
    runtime.fail('proxy_unreachable', `could not connect to ${target}`, { proxy: proxy.name });
  }
  if (entry.credentials?.password === 'wrong') {
    runtime.fail('proxy_auth_failed', 'the proxy rejected the credentials', {
      proxy: proxy.name,
    });
  }
  return {
    exitIp: behavior.exitIp,
    country: behavior.country,
    location: {
      country: behavior.country,
      countryCode: behavior.country,
      region: null,
      city: behavior.country === 'JP' ? 'Tokyo' : behavior.country === 'US' ? 'Los Angeles' : null,
      timezone:
        behavior.country === 'JP'
          ? 'Asia/Tokyo'
          : behavior.country === 'US'
            ? 'America/Los_Angeles'
            : null,
      source: 'Mock GeoIP',
    },
    latencyMs: jitter(behavior.latencyMs),
  };
}

/**
 * Checks settings that are not saved yet. Unreachable host names never answer and the
 * password "wrong" is rejected, so every outcome can be tried in the mock.
 */
export function checkDraft(
  runtime: MockRuntime,
  params: DraftProxy,
  label = `${params.host}:${params.port}`,
): ProxyCheck {
  if (isUnreachableHost(params.host)) {
    runtime.fail('proxy_unreachable', `could not connect to ${params.host}`, { proxy: label });
  }
  if (params.credentials?.password === 'wrong') {
    runtime.fail('proxy_auth_failed', 'the proxy rejected the credentials', { proxy: label });
  }
  return exitFor(runtime, params.host);
}

/** Where a proxy at `host` comes out: a saved proxy's exit, or a stand-in. */
export function exitFor(runtime: MockRuntime, host: string): ProxyCheck {
  const known = runtime.state.proxies.find(
    (entry) => entry.proxy.host === host.trim().toLowerCase(),
  );
  const behavior = known?.behavior ?? UNKNOWN_EXIT;
  return {
    exitIp: behavior.exitIp,
    country: behavior.country,
    location: {
      country: behavior.country,
      countryCode: behavior.country,
      region: null,
      city: behavior.country === 'JP' ? 'Tokyo' : behavior.country === 'US' ? 'Los Angeles' : null,
      timezone:
        behavior.country === 'JP'
          ? 'Asia/Tokyo'
          : behavior.country === 'US'
            ? 'America/Los_Angeles'
            : null,
      source: 'Mock GeoIP',
    },
    latencyMs: known ? jitter(behavior.latencyMs) : behavior.latencyMs,
  };
}

/** How a running account's connections through its proxy go. */
function healthOf(runtime: MockRuntime, entry: MockInstance): ProxyHealth {
  const { proxies, hiddenProxies } = runtime.state;
  const proxy = [...proxies, ...hiddenProxies].find(
    (candidate) => candidate.proxy.id === entry.instance.proxyId,
  );
  if (!proxy) return 'unknown';
  if (!proxy.behavior.reachable) return 'down';
  return proxy.credentials?.password === 'wrong' ? 'authFailed' : 'healthy';
}

/** Publishes how a running account's connections go, when that changed (`proxy.health`). */
export function reportProxyHealth(runtime: MockRuntime, entry: MockInstance): void {
  if (entry.status.state.kind !== 'running') return;
  const health = healthOf(runtime, entry);
  if (entry.status.proxyHealth === health) return;
  entry.status = { ...entry.status, proxyHealth: health };
  runtime.emit({
    event: 'proxy.health',
    data: { instance: entry.instance.id, proxy: entry.instance.proxyId, health },
  });
}
