// Xray JSON and WireGuard files, as the mock reads them.
import type { ProxyCredentials, ProxyProtocol } from '../types';
import {
  core,
  type Detail,
  fail,
  flowLabel,
  hostOf,
  label,
  malformed,
  methodOf,
  missing,
  type Parsed,
  portOf,
  record,
  type Server,
  securityLabel,
  serverOf,
  socks,
  textOf,
  transportLabel,
} from './proxyLinkParts';

// ── Xray JSON ──

const XRAY_PROTOCOLS = new Map<string, ProxyProtocol>([
  ['socks', 'socks5'],
  ['http', 'http'],
  ['shadowsocks', 'shadowsocks'],
  ['vmess', 'vmess'],
  ['vless', 'vless'],
  ['trojan', 'trojan'],
  ['hysteria', 'hysteria2'],
  ['hysteria2', 'hysteria2'],
  ['wireguard', 'wireguard'],
]);

const FORBIDDEN_PROTOCOLS = new Set(['freedom', 'blackhole', 'dns', 'loopback']);

function checkAllowed(outbound: Record<string, unknown>): string {
  const protocol = textOf(outbound.protocol).toLowerCase();
  if (protocol === '') return missing('protocol');
  if (FORBIDDEN_PROTOCOLS.has(protocol)) {
    fail(`the Xray configuration is not allowed: ${protocol}`);
  }
  if (!XRAY_PROTOCOLS.has(protocol)) {
    fail(`this kind of proxy link is not supported: ${label(protocol, 'protocol')}`);
  }
  return protocol;
}

/** One outbound, or the one tagged "proxy" (or the only one) of `{"outbounds": [...]}`. */
function outboundOf(config: Record<string, unknown>): Record<string, unknown> {
  if (!('outbounds' in config)) return config;
  if (!Array.isArray(config.outbounds)) return malformed();
  const outbounds = config.outbounds.map((value) => record(value) ?? malformed());
  for (const outbound of outbounds) checkAllowed(outbound);
  const tagged = outbounds.find((outbound) => outbound.tag === 'proxy');
  if (tagged) return tagged;
  return outbounds.length === 1 && outbounds[0]
    ? outbounds[0]
    : missing('an outbound tagged "proxy"');
}

/** `settings.vnext[0]` (VMess, VLESS), `settings.servers[0]`, or the flat `settings` of newer Xray. */
function serverEntry(settings: Record<string, unknown>): Record<string, unknown> {
  const list = Array.isArray(settings.vnext)
    ? settings.vnext
    : Array.isArray(settings.servers)
      ? settings.servers
      : [settings];
  return record(list[0]) ?? missing('server address');
}

function firstUser(entry: Record<string, unknown>): Record<string, unknown> {
  return (Array.isArray(entry.users) ? record(entry.users[0]) : null) ?? entry;
}

function xrayServer(protocol: ProxyProtocol, settings: Record<string, unknown>): Server {
  if (protocol === 'wireguard') {
    const peer = Array.isArray(settings.peers) ? record(settings.peers[0]) : null;
    const endpoint = textOf(peer?.endpoint);
    return endpoint === '' ? missing('endpoint') : serverOf(endpoint);
  }
  const entry = serverEntry(settings);
  const address = textOf(entry.address);
  if (address === '') return missing('server address');
  if (entry.port === undefined || entry.port === null) return missing('port');
  return { host: hostOf(address), port: portOf(entry.port) };
}

function xrayDetail(
  protocol: ProxyProtocol,
  outbound: Record<string, unknown>,
  settings: Record<string, unknown>,
): Detail {
  const stream = record(outbound.streamSettings);
  switch (protocol) {
    case 'shadowsocks':
      return [methodOf(textOf(serverEntry(settings).method))];
    case 'hysteria2':
      return ['QUIC'];
    case 'socks5':
    case 'wireguard':
      return [];
    default:
      return [
        transportLabel(textOf(stream?.network)),
        securityLabel(textOf(stream?.security)),
        protocol === 'vless' ? flowLabel(textOf(firstUser(serverEntry(settings)).flow)) : null,
      ];
  }
}

function xrayCredentials(settings: Record<string, unknown>): ProxyCredentials | null {
  const user = firstUser(serverEntry(settings));
  const username = textOf(user.user);
  const password = typeof user.pass === 'string' ? user.pass : '';
  if (username === '' && password === '') return null;
  if (username === '') return missing('user name');
  return password === '' ? missing('password') : { username, password };
}

/** An Xray outbound, or `{"outbounds": [...]}` with the one to use tagged "proxy". */
export function fromJson(text: string): Parsed {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return malformed();
  }
  const outbound = outboundOf(record(value) ?? malformed());
  const protocol = XRAY_PROTOCOLS.get(checkAllowed(outbound)) ?? malformed();
  const settings = record(outbound.settings) ?? missing('settings');
  const server = xrayServer(protocol, settings);
  if (protocol === 'socks5') return socks(server, xrayCredentials(settings), null);
  return core(protocol, server, xrayDetail(protocol, outbound, settings), null);
}

// ── WireGuard configuration file ──

export function fromWireGuardFile(text: string): Parsed {
  let section = '';
  const values = new Map<string, string>();
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.replace(/[#;].*$/, '').trim();
    if (line === '') continue;
    const header = /^\[(\w+)\]$/.exec(line);
    if (header) {
      section = header[1]?.toLowerCase() ?? '';
      continue;
    }
    const equals = line.indexOf('=');
    if (equals === -1) return malformed();
    const key = `${section}.${line.slice(0, equals).trim().toLowerCase()}`;
    if (!values.has(key)) values.set(key, line.slice(equals + 1).trim());
  }
  if (!values.get('interface.privatekey')) return missing('private key');
  if (!values.get('peer.publickey')) return missing('public key');
  const endpoint = values.get('peer.endpoint') || missing('endpoint');
  return core('wireguard', serverOf(endpoint), [], null);
}
