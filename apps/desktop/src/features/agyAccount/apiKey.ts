// What a key and an address of one's own may look like: the background service's own rules
// (`cm-proto`), so that what it would turn down is said right at the field.

const MAX_KEY = 512;
const MAX_ADDRESS = 2048;
/** The only ones a key may go to unencrypted: they are this very sandbox. */
const OWN_HOSTS: readonly string[] = ['127.0.0.1', 'localhost', '[::1]'];

export type KeyProblem = 'empty' | 'spaces' | 'characters' | 'tooLong';

/** Why it cannot be a key; null for one that may be. What it begins with is each service's own. */
export function keyProblem(text: string): KeyProblem | null {
  const key = text.trim();
  if (key === '') return 'empty';
  if (/\s/.test(key)) return 'spaces';
  if (!/^[\x21-\x7e]+$/.test(key)) return 'characters';
  return key.length > MAX_KEY ? 'tooLong' : null;
}

export type AddressProblem = 'notAddress' | 'notSecure' | 'extra' | 'tooLong';

type Address = { url: string; host: string } | { problem: AddressProblem };

/** An address of one's own as it is sent, and its host as people know it; null for none. */
export function readAddress(text: string): Address | null {
  const typed = text.trim();
  if (typed === '') return null;
  if (typed.length > MAX_ADDRESS) return { problem: 'tooLong' };
  if (!/^https?:\/\/[^\s/]/i.test(typed) || /\s/.test(typed)) return { problem: 'notAddress' };
  let parsed: URL;
  try {
    parsed = new URL(typed);
  } catch {
    return { problem: 'notAddress' };
  }
  const authority = typed.slice(typed.indexOf('//') + 2).split(/[/?#]/, 1)[0] ?? '';
  if (/[?#]/.test(typed) || authority.includes('@')) return { problem: 'extra' };
  if (parsed.protocol === 'http:' && !OWN_HOSTS.includes(parsed.hostname)) {
    return { problem: 'notSecure' };
  }
  // The service takes the scheme in small letters alone.
  const url = `${parsed.protocol}//${typed.slice(typed.indexOf('//') + 2)}`;
  return { url: url.replace(/\/+$/, ''), host: parsed.host };
}

export function addressProblem(text: string): AddressProblem | null {
  const address = readAddress(text);
  return address && 'problem' in address ? address.problem : null;
}
