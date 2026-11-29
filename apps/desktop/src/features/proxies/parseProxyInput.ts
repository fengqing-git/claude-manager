export interface ParsedProxy {
  host: string;
  port: number;
  username?: string;
  password?: string;
}

const SCHEMES = /^(socks5h?|socks):\/\//i;

function parsePort(text: string): number | null {
  if (!/^\d{1,5}$/.test(text)) return null;
  const port = Number(text);
  return port >= 1 && port <= 65535 ? port : null;
}

function decode(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

/** `host:port` or `[ipv6]:port`. */
function splitHostPort(text: string): { host: string; port: number } | null {
  const bracketed = /^\[([^\]]+)\]:(\d+)$/.exec(text);
  if (bracketed?.[1] && bracketed[2]) {
    const port = parsePort(bracketed[2]);
    return port ? { host: bracketed[1], port } : null;
  }
  const index = text.lastIndexOf(':');
  if (index <= 0) return null;
  const host = text.slice(0, index);
  // An unbracketed IPv6 address can't carry a port unambiguously.
  if (host.includes(':')) return null;
  const port = parsePort(text.slice(index + 1));
  return port ? { host, port } : null;
}

/** `user:password`, where the password may itself contain colons. */
function splitCredentials(text: string): { username: string; password: string } | null {
  const index = text.indexOf(':');
  if (index <= 0 || index === text.length - 1) return null;
  return { username: decode(text.slice(0, index)), password: decode(text.slice(index + 1)) };
}

/**
 * Reads the SOCKS5 formats people paste from providers into the fields:
 * `socks5://user:pass@host:port`, `user:pass@host:port`, `host:port:user:pass`, and
 * plain `host:port`. Returns null for anything else; share links of other schemes are read
 * by the background service (`proxy.parseLink`).
 */
export function parseProxyInput(input: string): ParsedProxy | null {
  let text = input.trim();
  if (text.length === 0 || /\s/.test(text)) return null;
  const hasScheme = SCHEMES.test(text);
  if (!hasScheme && /^[a-z][a-z0-9+.-]*:\/\//i.test(text)) return null;
  text = text.replace(SCHEMES, '').replace(/\/+$/, '');

  // user:pass@host:port; the last @ separates, since passwords may contain @.
  const at = text.lastIndexOf('@');
  if (at !== -1) {
    const address = splitHostPort(text.slice(at + 1));
    const credentials = splitCredentials(text.slice(0, at));
    return address && credentials ? { ...address, ...credentials } : null;
  }

  const plain = splitHostPort(text);
  if (plain) return plain;
  if (hasScheme) return null;

  // host:port:user:pass
  const parts = text.split(':');
  if (parts.length >= 4) {
    const [host = '', portText = '', username = '', ...rest] = parts;
    const port = parsePort(portText);
    const password = rest.join(':');
    if (host && port && username && password) return { host, port, username, password };
  }
  return null;
}
