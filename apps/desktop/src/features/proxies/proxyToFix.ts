import type { ApiError, ProxyServer } from '@/ipc/types';

/**
 * The saved proxy to open for an error about one: the proxy gone through first when that is
 * what doesn't work, else the one the error names.
 */
export function proxyToFix(
  error: ApiError,
  proxies: readonly ProxyServer[] | undefined,
): ProxyServer | undefined {
  const { proxy, front } = error.params ?? {};
  const name = error.code === 'proxy_front_unreachable' ? (front ?? proxy) : proxy;
  return proxies?.find((candidate) => candidate.name === name);
}
