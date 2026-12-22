import type { ProxyLinkPreview, ProxyServer } from '@/ipc/types';
import { proxyNameProblem } from '@/lib/validation';

const URL_SCHEME = /^[a-z][a-z0-9+.-]*:\/\//i;
const MAX_NAME_CHARS = 40;

/**
 * Whether pasted text is a share link (`vless://`, `hy2://`, …), Xray JSON, or a WireGuard
 * file: things only the background service reads. Nothing else of the text is looked at.
 */
export function looksLikeProxyLink(input: string): boolean {
  const text = input.trim();
  return URL_SCHEME.test(text) || text.startsWith('{') || /^\[(interface|peer)\]/i.test(text);
}

/**
 * Whether the background service keeps the proxy as a link, for the bundled proxy engine to
 * run: any protocol but SOCKS5, and a SOCKS5 server behind a front node. Of the SOCKS5 ones
 * only those have a detail.
 */
export function isLinkProxy(proxy: Pick<ProxyServer, 'protocol' | 'detail'>): boolean {
  return proxy.protocol !== 'socks5' || proxy.detail !== null;
}

/** `host:port`, with an IPv6 address in brackets. */
export function proxyAddress(host: string, port: number): string {
  return host.includes(':') ? `[${host}]:${port}` : `${host}:${port}`;
}

function fitName(text: string): string {
  const clean = text
    .replace(/\p{Cc}/gu, ' ')
    .replace(/\s+/g, ' ')
    .trim();
  return [...clean].slice(0, MAX_NAME_CHARS).join('').trim();
}

/** A name for a proxy at `host`: the first part of a host name, or a whole IP address. */
export function nameFromHost(host: string): string {
  const isAddress = host.includes(':') || /^[\d.]+$/.test(host);
  return fitName(isAddress ? host : (host.split('.')[0] ?? host));
}

/** The link's own name when it makes a valid proxy name, else one from its server. */
export function suggestedName(preview: Pick<ProxyLinkPreview, 'name' | 'host'>): string {
  const own = fitName(preview.name ?? '');
  return own && !proxyNameProblem(own) ? own : nameFromHost(preview.host);
}
