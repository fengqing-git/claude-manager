// Pieces the mock link readers share: errors, addresses, names and detail labels.
import { isUdpProtocol } from '@/features/proxies/proxyFront';
import { isValidPort, normalizeHost } from '@/lib/validation';
import type { ProxyCredentials, ProxyLinkPreview, ProxyProtocol } from '../types';

export const MAX_LINK_BYTES = 16 * 1024;

/** A link the daemon would refuse (`proxy_link_invalid`), with the `reason` it gives for some. */
export class ProxyLinkError extends Error {
  readonly reason: string | undefined;

  constructor(message: string, reason?: string) {
    super(message);
    this.reason = reason;
  }
}

export interface ParsedMockLink {
  preview: ProxyLinkPreview;
  /** The user name and password of a plain SOCKS5 server; null for all that stays a link. */
  credentials: ProxyCredentials | null;
}

export interface Server {
  host: string;
  port: number;
}

export type Detail = (string | null)[];
export type Parsed = ParsedMockLink;

export function fail(message: string, reason?: string): never {
  throw new ProxyLinkError(message, reason);
}

export const malformed = (): never => fail('the proxy link could not be read');
export const missing = (what: string): never => fail(`the proxy link is missing: ${what}`);
export const unsupportedSetting = (name: string): never =>
  fail(`the proxy link has an unsupported setting: ${name}`);

/** A value safe to repeat in a message: a short keyword, never a secret. */
export function label(value: string, fallback: string): string {
  return /^[a-z0-9][a-z0-9_-]{0,15}$/i.test(value) ? value.toLowerCase() : fallback;
}

export function decode(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

export function fromBase64(text: string): string | null {
  const clean = text.replace(/\s/g, '').replace(/-/g, '+').replace(/_/g, '/').replace(/=+$/, '');
  if (!/^[A-Za-z0-9+/]+$/.test(clean) || clean.length % 4 === 1) return null;
  try {
    const binary = atob(clean.padEnd(Math.ceil(clean.length / 4) * 4, '='));
    const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0));
    return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
  } catch {
    return null;
  }
}

export function nameOf(fragment: string | null): string | null {
  const name = fragment === null ? '' : decode(fragment).trim();
  return name === '' ? null : name;
}

export function hostOf(text: string): string {
  if (text.trim() === '') return missing('server address');
  return normalizeHost(text) ?? fail('the proxy server address is not valid');
}

export function portOf(value: unknown): number {
  let port = Number.NaN;
  if (typeof value === 'number') port = value;
  else if (typeof value === 'string' && /^\d{1,5}$/.test(value.trim())) port = Number(value.trim());
  return isValidPort(port) ? port : fail('the proxy server port is not valid');
}

/** `host:port` or `[ipv6]:port`; `defaultPort` stands in for a missing port. */
export function serverOf(address: string, defaultPort?: number): Server {
  const bracketed = /^(\[[^\]]*\])(?::(.*))?$/.exec(address);
  let hostText = address;
  let portText: string | undefined;
  if (bracketed) {
    hostText = bracketed[1] ?? '';
    portText = bracketed[2];
  } else if (address.includes(':')) {
    const colon = address.lastIndexOf(':');
    hostText = address.slice(0, colon);
    portText = address.slice(colon + 1);
    // An IPv6 address carries a port only in brackets.
    if (hostText.includes(':')) fail('the proxy server address is not valid');
  }
  const host = hostOf(decode(hostText));
  if (portText === undefined || portText === '') {
    return { host, port: defaultPort ?? missing('port') };
  }
  return { host, port: portOf(portText) };
}

export interface LinkParts {
  /** Still percent-encoded; null without an `@`. */
  userinfo: string | null;
  address: string;
  params: URLSearchParams;
  name: string | null;
}

export function splitLink(text: string): LinkParts {
  let rest = text.slice(text.indexOf('://') + 3);
  const hashAt = rest.indexOf('#');
  const name = nameOf(hashAt === -1 ? null : rest.slice(hashAt + 1));
  if (hashAt !== -1) rest = rest.slice(0, hashAt);
  const queryAt = rest.indexOf('?');
  const params = new URLSearchParams(queryAt === -1 ? '' : rest.slice(queryAt + 1));
  if (queryAt !== -1) rest = rest.slice(0, queryAt);
  const slashAt = rest.indexOf('/');
  const authority = slashAt === -1 ? rest : rest.slice(0, slashAt);
  const at = authority.lastIndexOf('@');
  return {
    userinfo: at === -1 ? null : authority.slice(0, at),
    address: authority.slice(at + 1),
    params,
    name,
  };
}

/** `user:password`, the password possibly holding colons. */
export function splitPair(text: string): [string, string] | null {
  const colon = text.indexOf(':');
  return colon === -1 ? null : [text.slice(0, colon), text.slice(colon + 1)];
}

export function joinDetail(parts: Detail): string | null {
  const shown = parts.filter((part): part is string => part !== null && part !== '');
  return shown.length > 0 ? shown.join(' · ') : null;
}

/** Whether a node is reached over UDP, by its protocol or transport; `alpn` is what TLS offers. */
export function isUdpNode(protocol: ProxyProtocol, network: string, alpn: string): boolean {
  const transport = TRANSPORTS.get(network.trim().toLowerCase());
  return (
    isUdpProtocol(protocol) ||
    transport === 'mKCP' ||
    (transport === 'XHTTP' && alpn.trim().toLowerCase() === 'h3')
  );
}

export function core(
  protocol: ProxyProtocol,
  server: Server,
  detail: Detail,
  name: string | null,
  { insecure = false, overUdp = isUdpProtocol(protocol) } = {},
): Parsed {
  const preview: ProxyLinkPreview = {
    protocol,
    host: server.host,
    port: server.port,
    detail: joinDetail(detail),
    name,
    hasCredentials: false,
    insecure,
    overUdp,
  };
  return { preview, credentials: null };
}

export function socks(
  server: Server,
  credentials: ProxyCredentials | null,
  name: string | null,
): Parsed {
  const preview: ProxyLinkPreview = {
    protocol: 'socks5',
    host: server.host,
    port: server.port,
    detail: null,
    name,
    hasCredentials: credentials !== null,
    insecure: false,
    overUdp: false,
  };
  return { preview, credentials };
}

// ── Transport and security labels ──

export const TRANSPORTS = new Map<string, string | null>([
  ['', null],
  ['tcp', null],
  ['raw', null],
  ['ws', 'WebSocket'],
  ['websocket', 'WebSocket'],
  ['grpc', 'gRPC'],
  ['h2', 'HTTP/2'],
  ['http', 'HTTP/2'],
  ['httpupgrade', 'HTTPUpgrade'],
  ['xhttp', 'XHTTP'],
  ['splithttp', 'XHTTP'],
  ['kcp', 'mKCP'],
  ['mkcp', 'mKCP'],
]);

export function transportLabel(type: string): string | null {
  const key = type.trim().toLowerCase();
  if (!TRANSPORTS.has(key)) return unsupportedSetting(label(key, 'type'));
  return TRANSPORTS.get(key) ?? null;
}

export function securityLabel(security: string): string | null {
  switch (security.trim().toLowerCase()) {
    case '':
    case 'none':
      return null;
    case 'tls':
      return 'TLS';
    case 'reality':
      return 'REALITY';
    default:
      return unsupportedSetting(label(security.trim(), 'security'));
  }
}

export function flowLabel(flow: string): string | null {
  if (flow === '') return null;
  return flow === 'xtls-rprx-vision' ? 'Vision' : unsupportedSetting('flow');
}

export const SHADOWSOCKS_METHODS = new Set([
  '2022-blake3-aes-128-gcm',
  '2022-blake3-aes-256-gcm',
  '2022-blake3-chacha20-poly1305',
  'none',
  'aes-128-gcm',
  'aes-192-gcm',
  'aes-256-gcm',
  'chacha20-ietf-poly1305',
  'xchacha20-ietf-poly1305',
  'aes-128-ctr',
  'aes-192-ctr',
  'aes-256-ctr',
  'aes-128-cfb',
  'aes-192-cfb',
  'aes-256-cfb',
  'rc4-md5',
  'chacha20-ietf',
  'xchacha20',
]);

/** A cipher the core knows; anything else may be a misplaced password, so it isn't repeated. */
export function methodOf(value: string): string {
  const method = value.trim().toLowerCase();
  return SHADOWSOCKS_METHODS.has(method) ? method : unsupportedSetting('method');
}

export const SHADOWSOCKS_PLUGINS = new Set(['obfs-local', 'simple-obfs', 'v2ray-plugin']);

export function pluginLabel(plugin: string): string | null {
  const name = plugin.split(';')[0]?.trim() ?? '';
  if (name === '') return null;
  return SHADOWSOCKS_PLUGINS.has(name) ? name : unsupportedSetting('plugin');
}

export function record(value: unknown): Record<string, unknown> | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : null;
}

export function textOf(value: unknown): string {
  if (typeof value === 'string') return value.trim();
  return typeof value === 'number' ? String(value) : '';
}
