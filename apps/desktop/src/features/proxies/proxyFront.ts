import type { ProxyProtocol, ProxyServer } from '@/ipc/types';

const UDP_PROTOCOLS: ReadonlySet<ProxyProtocol> = new Set(['hysteria2', 'wireguard']);

/** Whether a protocol always runs over UDP, which another proxy may not carry. */
export function isUdpProtocol(protocol: ProxyProtocol): boolean {
  return UDP_PROTOCOLS.has(protocol);
}

/** Whether a proxy was pasted together with front nodes: the background service says "chained". */
export function hasOwnFront(detail: string | null | undefined): boolean {
  return detail?.split(' · ').includes('chained') ?? false;
}

/**
 * Whether this computer reaches a saved proxy over UDP, as far as its record tells. One with
 * front nodes of its own is reached through those, and only the background service knows how.
 */
export function isSavedOverUdp({ protocol, detail }: ProxyServer): boolean {
  if (hasOwnFront(detail)) return false;
  return isUdpProtocol(protocol) || (detail?.split(' · ').includes('mKCP') ?? false);
}
