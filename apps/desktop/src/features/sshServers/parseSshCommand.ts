import { normalizeHost } from '@/lib/validation';

export interface ParsedSshTarget {
  host: string;
  port?: number;
  user?: string;
}

// ssh(1) options that take a value, so the word after them is never the destination.
const WITH_VALUE = new Set('BbcDEeFIiJLlmOopQRSWw'.split(''));

/** Splits like a shell would for one line: quotes group words, a backslash escapes. */
function words(text: string): string[] | null {
  const result: string[] = [];
  let current = '';
  let quote: '"' | "'" | null = null;
  let started = false;
  for (let index = 0; index < text.length; index += 1) {
    const character = text[index] ?? '';
    if (quote) {
      if (character === quote) quote = null;
      else current += character;
    } else if (character === '"' || character === "'") {
      quote = character;
      started = true;
    } else if (character === '\\' && index + 1 < text.length) {
      index += 1;
      current += text[index];
      started = true;
    } else if (/\s/.test(character)) {
      if (started) result.push(current);
      current = '';
      started = false;
    } else {
      current += character;
      started = true;
    }
  }
  if (quote) return null;
  if (started) result.push(current);
  return result;
}

function parsePort(text: string): number | undefined | null {
  if (!/^\d{1,5}$/.test(text)) return null;
  const port = Number(text);
  return port >= 1 && port <= 65535 ? port : null;
}

/** `[user@]host[:port]`, `ssh://[user@]host[:port]`, IPv6 in brackets or bare. */
function parseDestination(text: string): ParsedSshTarget | null {
  let rest = text.replace(/^ssh:\/\//i, '').replace(/\/$/, '');
  let user: string | undefined;
  const at = rest.lastIndexOf('@');
  if (at !== -1) {
    user = rest.slice(0, at);
    rest = rest.slice(at + 1);
    if (!user) return null;
  }
  let host = rest;
  let port: number | undefined;
  const bracketed = /^\[([^\]]+)\](?::(\d+))?$/.exec(rest);
  if (bracketed) {
    host = bracketed[1] ?? '';
    if (bracketed[2] !== undefined) {
      const parsed = parsePort(bracketed[2]);
      if (parsed === null || parsed === undefined) return null;
      port = parsed;
    }
  } else if ((rest.match(/:/g) ?? []).length === 1) {
    const [name = '', portText = ''] = rest.split(':');
    const parsed = parsePort(portText);
    if (parsed === null || parsed === undefined) return null;
    host = name;
    port = parsed;
  }
  const normalized = normalizeHost(host);
  if (!normalized) return null;
  return { host: normalized, ...(port ? { port } : {}), ...(user ? { user } : {}) };
}

/**
 * Reads what people copy from their notes or a terminal: `ssh -p 2222 user@host`,
 * `ssh -l user host`, `ssh -o Port=2222 host`, `ssh://user@host:2222`, or `user@host:port`.
 * Null when the text names no server this way.
 */
export function parseSshCommand(input: string): ParsedSshTarget | null {
  const text = input.trim().replace(/^\$\s+/, '');
  if (!text) return null;
  const parts = words(text);
  if (!parts || parts.length === 0) return null;
  const isCommand = parts[0] === 'ssh';
  if (!isCommand) {
    // A bare destination must say more than a host name, or anything typed would match.
    if (parts.length !== 1) return null;
    const only = parts[0] ?? '';
    if (!/[@:]|^ssh:\/\//i.test(only)) return null;
    return parseDestination(only);
  }

  let port: number | undefined;
  let user: string | undefined;
  let destination: string | null = null;
  // Options may come before or after the destination, as ssh allows; the next plain word
  // after the destination is the remote command, which ends the reading.
  for (let index = 1; index < parts.length; index += 1) {
    const part = parts[index] ?? '';
    if (part === '--') {
      destination ??= parts[index + 1] ?? null;
      break;
    }
    if (!part.startsWith('-') || part === '-') {
      if (destination !== null) break;
      destination = part;
      continue;
    }
    // Flags may be grouped (`-vvp2222`); the first one that takes a value ends the group.
    for (let at = 1; at < part.length; at += 1) {
      const flag = part[at] ?? '';
      if (!WITH_VALUE.has(flag)) continue;
      let value = part.slice(at + 1);
      if (!value) {
        index += 1;
        value = parts[index] ?? '';
      }
      if (flag === 'p') {
        const parsed = parsePort(value);
        if (!parsed) return null;
        port = parsed;
      } else if (flag === 'l') {
        user = value;
      } else if (flag === 'o') {
        const [key = '', ...values] = value.split('=');
        const optionValue = values.join('=').trim();
        if (/^port$/i.test(key.trim())) {
          const parsed = parsePort(optionValue);
          if (!parsed) return null;
          port = parsed;
        } else if (/^user$/i.test(key.trim())) {
          user = optionValue;
        }
      }
      break;
    }
  }
  if (!destination) return null;
  const target = parseDestination(destination);
  if (!target) return null;
  // `-p` wins over a port in the destination; a user in the destination wins over `-l`.
  return {
    host: target.host,
    ...((port ?? target.port) ? { port: port ?? target.port } : {}),
    ...((target.user ?? user) ? { user: target.user ?? user } : {}),
  };
}

/** A registrable name from a host: its first label, or the address itself for an IP. */
export function nameFromHost(host: string): string {
  const isAddress = /^[\d.]+$/.test(host) || host.includes(':');
  const base = isAddress ? host.replace(/:/g, '-') : (host.split('.')[0] ?? host);
  return base.replace(/[^A-Za-z0-9._-]/g, '-').slice(0, 64);
}
