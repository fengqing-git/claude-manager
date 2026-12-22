// A small stand-in for the daemon's link reader (cm-proxy-link): enough of every format to
// try the forms. Messages are the daemon's English text and never repeat a link's secrets.
import type { ProxyCredentials } from '../types';
import { fromJson, fromWireGuardFile } from './proxyLinkFiles';
import {
  core,
  decode,
  fail,
  flowLabel,
  fromBase64,
  hostOf,
  isUdpNode,
  type LinkParts,
  MAX_LINK_BYTES,
  malformed,
  methodOf,
  missing,
  type Parsed,
  type ParsedMockLink,
  pluginLabel,
  portOf,
  record,
  securityLabel,
  serverOf,
  socks,
  splitLink,
  splitPair,
  textOf,
  transportLabel,
  unsupportedSetting,
} from './proxyLinkParts';

export { type ParsedMockLink, ProxyLinkError } from './proxyLinkParts';

// ── Share links ──

function param(parts: LinkParts, name: string): string {
  return parts.params.get(name)?.trim() ?? '';
}

function vless(text: string): Parsed {
  const parts = splitLink(text);
  if (!parts.userinfo) return missing('user ID');
  const encryption = param(parts, 'encryption');
  if (encryption !== '' && encryption !== 'none') unsupportedSetting('encryption');
  const security = param(parts, 'security');
  const detail = [
    transportLabel(param(parts, 'type')),
    securityLabel(security),
    flowLabel(param(parts, 'flow')),
  ];
  return core('vless', serverOf(parts.address), detail, parts.name, {
    insecure: security === '' || security === 'none',
    overUdp: isUdpNode('vless', param(parts, 'type'), param(parts, 'alpn')),
  });
}

function trojan(text: string): Parsed {
  const parts = splitLink(text);
  if (!parts.userinfo) return missing('password');
  const security = parts.params.has('security') ? param(parts, 'security') : 'tls';
  const detail = [transportLabel(param(parts, 'type')), securityLabel(security)];
  return core('trojan', serverOf(parts.address, 443), detail, parts.name, {
    insecure: security === 'none',
    overUdp: isUdpNode('trojan', param(parts, 'type'), param(parts, 'alpn')),
  });
}

function vmess(text: string): Parsed {
  const body = text.slice('vmess://'.length);
  const json = fromBase64(decode(body)) ?? malformed();
  let config: Record<string, unknown> | null = null;
  try {
    config = record(JSON.parse(json));
  } catch {
    return malformed();
  }
  if (!config) return malformed();
  if (textOf(config.id) === '') return missing('user ID');
  const address = textOf(config.add);
  if (textOf(config.port) === '') return missing('port');
  const server = { host: hostOf(address), port: portOf(textOf(config.port)) };
  const detail = [transportLabel(textOf(config.net)), securityLabel(textOf(config.tls))];
  const name = textOf(config.ps);
  return core('vmess', server, detail, name === '' ? null : name, {
    overUdp: isUdpNode('vmess', textOf(config.net), textOf(config.alpn)),
  });
}

function shadowsocks(text: string): Parsed {
  const body = text.slice('ss://'.length);
  const main = body.split(/[?#]/)[0] ?? '';
  let pair: string;
  let parts: LinkParts;
  if (main.includes('@')) {
    // SIP002: base64url(method:password), or percent-encoded for 2022 ciphers.
    parts = splitLink(text);
    const userinfo = decode(parts.userinfo ?? '');
    pair = userinfo.includes(':') ? userinfo : (fromBase64(userinfo) ?? malformed());
  } else {
    // Legacy: base64(method:password@host:port).
    const decoded = fromBase64(decode(main.replace(/\/$/, ''))) ?? malformed();
    const at = decoded.lastIndexOf('@');
    if (at === -1) return malformed();
    parts = { ...splitLink(text), address: decoded.slice(at + 1) };
    pair = decoded.slice(0, at);
  }
  const [methodText, password] = splitPair(pair) ?? malformed();
  const method = methodOf(methodText);
  if (password === '' && method !== 'none') return missing('password');
  const detail = [method, pluginLabel(param(parts, 'plugin'))];
  return core('shadowsocks', serverOf(parts.address), detail, parts.name);
}

function hysteria2(text: string): Parsed {
  const parts = splitLink(text);
  const obfs = param(parts, 'obfs').toLowerCase();
  if (obfs !== '' && obfs !== 'salamander') unsupportedSetting('obfs');
  if (obfs === 'salamander' && param(parts, 'obfs-password') === '') {
    return missing('obfuscation password');
  }
  const detail = ['QUIC', obfs === 'salamander' ? 'Salamander' : null];
  return core('hysteria2', serverOf(parts.address, 443), detail, parts.name);
}

/** `user:password`, or v2rayN's base64 of it. */
function socksCredentials(userinfo: string | null): ProxyCredentials | null {
  if (userinfo === null) return null;
  const encoded = userinfo.includes(':') ? null : fromBase64(decode(userinfo));
  const [username = '', password = ''] = (encoded?.includes(':') ? splitPair(encoded) : null) ??
    splitPair(userinfo)?.map(decode) ?? [decode(userinfo)];
  if (username === '') return missing('user name');
  if (password === '') return missing('password');
  return { username, password };
}

function socksLink(text: string): Parsed {
  const parts = splitLink(text);
  return socks(serverOf(parts.address), socksCredentials(parts.userinfo), parts.name);
}

function httpLink(text: string): Parsed {
  const parts = splitLink(text);
  const isSecure = text.toLowerCase().startsWith('https:');
  if (parts.userinfo !== null) socksCredentials(parts.userinfo);
  const server = serverOf(parts.address, isSecure ? 443 : 80);
  return core('http', server, [isSecure ? 'TLS' : null], parts.name);
}

function wireguardLink(text: string): Parsed {
  const parts = splitLink(text);
  if (!parts.userinfo) return missing('private key');
  if (param(parts, 'publickey') === '' && param(parts, 'public_key') === '') {
    return missing('public key');
  }
  return core('wireguard', serverOf(parts.address), [], parts.name);
}

const LINKS = new Map<string, (text: string) => Parsed>([
  ['vless', vless],
  ['vmess', vmess],
  ['trojan', trojan],
  ['ss', shadowsocks],
  ['hysteria2', hysteria2],
  ['hy2', hysteria2],
  ['socks5', socksLink],
  ['socks5h', socksLink],
  ['socks', socksLink],
  ['http', httpLink],
  ['https', httpLink],
  ['wireguard', wireguardLink],
  ['wg', wireguardLink],
]);

/** `user:pass@host:port`, `host:port`, or `host:port:user:pass`, as providers hand them out. */
function bareSocks(text: string): Parsed {
  const at = text.lastIndexOf('@');
  if (at !== -1) {
    return socks(serverOf(text.slice(at + 1)), socksCredentials(text.slice(0, at)), null);
  }
  const fields = text.split(':');
  if (text.startsWith('[') || fields.length === 2) return socks(serverOf(text), null, null);
  if (fields.length < 4) return malformed();
  const [host = '', port = '', username = '', ...rest] = fields;
  const password = rest.join(':');
  if (!username || !password) return missing('password');
  return socks(serverOf(`${host}:${port}`), { username, password }, null);
}

/**
 * Reads a share link, Xray JSON, a WireGuard file, or a plain SOCKS5 address the way the
 * daemon's `proxy.parseLink` does. Throws `ProxyLinkError` for anything it would refuse.
 */
export function parseMockLink(input: string): ParsedMockLink {
  const text = input.trim();
  if (text === '') return fail('the proxy link is empty');
  if (new TextEncoder().encode(text).length > MAX_LINK_BYTES) {
    return fail('the proxy link is too long');
  }
  if (text.startsWith('{')) return fromJson(text);
  if (/^\[(interface|peer)\]/i.test(text)) return fromWireGuardFile(text);
  if (/\s/.test(text)) return malformed();
  const scheme = /^([a-z][a-z0-9+.-]*):\/\//i.exec(text)?.[1]?.toLowerCase();
  if (scheme === undefined) return bareSocks(text);
  const read = LINKS.get(scheme);
  return read
    ? read(text)
    : fail(`this kind of proxy link is not supported: ${scheme.slice(0, 16)}`);
}
