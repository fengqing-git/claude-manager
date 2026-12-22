// Xray JSON and WireGuard files, as the mock reads them.
import { credentialsProblem } from '@/lib/validation';
import type { ProxyCredentials, ProxyProtocol } from '../types';
import {
  core,
  type Detail,
  fail,
  flowLabel,
  hostOf,
  isUdpNode,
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

type Outbound = Record<string, unknown>;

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

function checkAllowed(outbound: Outbound): string {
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

/** One outbound, or those of `{"outbounds": [...]}`. */
function outboundsOf(config: Outbound): Outbound[] {
  if (!('outbounds' in config)) return [config];
  if (!Array.isArray(config.outbounds)) return missing('outbound');
  return config.outbounds.map((value) => record(value) ?? malformed());
}

const CHAIN_PROBLEMS = {
  front_missing: 'a front node is missing',
  same_tag: 'two nodes have the same tag',
  front_loop: 'the nodes go through each other',
  several_proxies: 'it holds more than one proxy',
} as const;

const notOneChain = (reason: keyof typeof CHAIN_PROBLEMS): never =>
  fail(`the proxy configuration is not one chain: ${CHAIN_PROBLEMS[reason]}`, reason);

/** The tag of the outbound this one goes through; older configs name it in `proxySettings`. */
function nextHop(outbound: Outbound): string {
  const sockopt = record(record(outbound.streamSettings)?.sockopt);
  return textOf(sockopt?.dialerProxy) || textOf(record(outbound.proxySettings)?.tag);
}

function frontOf(outbound: Outbound, outbounds: Outbound[]): Outbound | undefined {
  const hop = nextHop(outbound);
  return hop === '' ? undefined : outbounds.find((other) => textOf(other.tag) === hop);
}

/** The only outbound no other goes through, then the front nodes it goes through, in order. */
function chainOf(outbounds: Outbound[]): [Outbound, ...Outbound[]] {
  if (outbounds.length === 0) return missing('outbound');
  const tags = outbounds.map((outbound) => textOf(outbound.tag)).filter(Boolean);
  if (new Set(tags).size < tags.length) return notOneChain('same_tag');
  const hops = outbounds.map(nextHop).filter(Boolean);
  if (hops.some((hop) => !tags.includes(hop))) return notOneChain('front_missing');
  const [exit, another] = outbounds.filter((outbound) => !hops.includes(textOf(outbound.tag)));
  if (!exit) return notOneChain('front_loop');
  if (another) return notOneChain('several_proxies');
  const chain: [Outbound, ...Outbound[]] = [exit];
  for (let front = frontOf(exit, outbounds); front; front = frontOf(front, outbounds)) {
    if (chain.includes(front)) return notOneChain('front_loop');
    chain.push(front);
  }
  return chain.length === outbounds.length ? chain : notOneChain('several_proxies');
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
  outbound: Outbound,
  settings: Record<string, unknown>,
): Detail {
  const stream = record(outbound.streamSettings);
  switch (protocol) {
    case 'shadowsocks':
      return [methodOf(textOf(serverEntry(settings).method))];
    case 'hysteria2':
      return ['QUIC'];
    case 'socks5':
      return [securityLabel(textOf(stream?.security))];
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

const badCredentials = (): never =>
  fail('the proxy user name and password must each be 1 to 255 bytes', 'credentials');

function xrayCredentials(settings: Record<string, unknown>): ProxyCredentials | null {
  const user = firstUser(serverEntry(settings));
  if (user.user === undefined && user.pass === undefined) return null;
  const username = textOf(user.user);
  const password = typeof user.pass === 'string' ? user.pass : '';
  return credentialsProblem(username, password) ? badCredentials() : { username, password };
}

/** The ways to write an account. Xray reads only `user` with `pass`. */
const ACCOUNT_KEYS = ['users', 'accounts', 'user', 'username', 'pass', 'password'];

const listOf = (value: unknown): unknown[] => (Array.isArray(value) ? value : []);

const hasAccount = ({ user, pass }: Record<string, unknown>): boolean =>
  typeof user === 'string' && typeof pass === 'string' && !credentialsProblem(user, pass);

function isWritten(value: unknown): boolean {
  if (Array.isArray(value)) return value.length > 0;
  return value !== undefined && value !== null && value !== '';
}

/**
 * In a chain SOCKS5 runs in Xray, which takes one server and one account: beside a flat address,
 * else in `users`. One written anywhere else would be left out, so it is refused.
 */
function checkSocks(outbound: Outbound): void {
  if (checkAllowed(outbound) !== 'socks') return;
  const settings = record(outbound.settings) ?? missing('settings');
  const isFlat = 'address' in settings;
  const servers = listOf(settings.servers);
  const server = isFlat ? settings : (record(servers[0]) ?? missing('server'));
  const users = listOf(server.users);
  if ((!isFlat && servers.length > 1) || users.length > 1) {
    fail('a SOCKS5 server takes one address and one user', 'one_server');
  }
  if (hasAccount(isFlat ? server : (record(users[0]) ?? {}))) return;
  const places = [settings, server];
  if (places.some((place) => ACCOUNT_KEYS.some((key) => isWritten(place[key])))) badCredentials();
}

function isReachedOverUdp(node: Outbound): boolean {
  const protocol = XRAY_PROTOCOLS.get(checkAllowed(node)) ?? malformed();
  const stream = record(node.streamSettings);
  const alpn = listOf(record(stream?.tlsSettings)?.alpn);
  return isUdpNode(protocol, textOf(stream?.network), alpn.map(textOf).join(','));
}

/** The exit's tag, unless it is the `proxy` that clients give their nodes. */
function exitName(exit: Outbound): string | null {
  const tag = textOf(exit.tag);
  return tag === '' || tag === 'proxy' ? null : tag;
}

/** An Xray outbound, or `{"outbounds": [...]}`: the proxy with the front nodes it goes through. */
export function fromJson(text: string): Parsed {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return malformed();
  }
  const [exit, ...fronts] = chainOf(outboundsOf(record(value) ?? malformed()));
  const protocol = XRAY_PROTOCOLS.get(checkAllowed(exit)) ?? malformed();
  for (const front of fronts) checkAllowed(front);
  const isChained = fronts.length > 0;
  if (isChained) {
    for (const node of [exit, ...fronts]) checkSocks(node);
  }
  const name = exitName(exit);
  // The last node is the one this computer connects to.
  const overUdp = isReachedOverUdp(fronts.at(-1) ?? exit);
  const settings = record(exit.settings) ?? missing('settings');
  const server = xrayServer(protocol, settings);
  // On its own it is an ordinary SOCKS5 proxy; behind a front node it stays a link.
  if (protocol === 'socks5' && !isChained) return socks(server, xrayCredentials(settings), name);
  const detail = xrayDetail(protocol, exit, settings);
  return core(protocol, server, [...detail, isChained ? 'chained' : null], name, { overUdp });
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
