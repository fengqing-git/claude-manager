/** The links of a developer's profile, in the order the store's plugin pages show them. */
export const PROFILE_LINKS = ['website', 'support', 'privacy'] as const;

export type ProfileLink = (typeof PROFILE_LINKS)[number];

/**
 * `MAX_DEVELOPER_LINK_CHARS`, `MAX_DEVELOPER_AVATAR_BYTES` (in megabytes) and
 * `MAX_DEVELOPER_AVATAR_SIDE` in cm-proto.
 */
export const PROFILE_LIMITS = {
  linkChars: 500,
  avatarMegabytes: 5,
  avatarSide: 8192,
} as const;

/** Why the store would not keep a link. */
export type LinkProblem = 'notHttps' | 'notDomain' | 'credentials' | 'tooLong' | 'invalid';

export type LinkCheck =
  | { kind: 'remove' }
  | { kind: 'keep'; link: string }
  | { kind: 'refuse'; problem: LinkProblem };

const HIDDEN = /[\p{Cc}\u200b-\u200f\u2028-\u202e\u2060-\u2069\ufeff]/u;
/** A scheme, but not a host followed by its port, as in `example.com:8443`. */
const SCHEME = /^[a-z][a-z\d+.-]*:(?!\d)/i;
const IPV4 = /^\d+(\.\d+){3}$/;

function characters(text: string): number {
  return [...text].length;
}

function isDomain(hostname: string): boolean {
  const host = hostname.toLowerCase();
  return (
    host.includes('.') &&
    !host.endsWith('.') &&
    !host.startsWith('[') &&
    !IPV4.test(host) &&
    host !== 'localhost' &&
    !host.endsWith('.localhost')
  );
}

/**
 * What the store would keep for `text`, checked as the daemon checks it before sending:
 * `https://` on a domain name (no IP address, no `localhost`), without a user name, password,
 * spaces or hidden characters, at most 500 characters as typed and as written the standard way.
 * An address typed without a scheme reads as `https://`; nothing at all takes the link off.
 */
export function checkLink(text: string): LinkCheck {
  const trimmed = text.trim();
  if (trimmed === '') return { kind: 'remove' };
  const given = SCHEME.test(trimmed) ? trimmed : `https://${trimmed}`;
  if (/\s/u.test(given) || HIDDEN.test(given)) return { kind: 'refuse', problem: 'invalid' };
  if (characters(given) > PROFILE_LIMITS.linkChars) return { kind: 'refuse', problem: 'tooLong' };
  let url: URL;
  try {
    url = new URL(given);
  } catch {
    return { kind: 'refuse', problem: 'invalid' };
  }
  if (url.protocol !== 'https:') return { kind: 'refuse', problem: 'notHttps' };
  if (url.username !== '' || url.password !== '') {
    return { kind: 'refuse', problem: 'credentials' };
  }
  if (!isDomain(url.hostname)) return { kind: 'refuse', problem: 'notDomain' };
  if (characters(url.href) > PROFILE_LIMITS.linkChars) {
    return { kind: 'refuse', problem: 'tooLong' };
  }
  return { kind: 'keep', link: url.href };
}

/** A kept link as people read it: without `https://`, nor the lone `/` after a bare site. */
export function shownLink(link: string): string {
  const bare = link.replace(/^https:\/\//i, '');
  return bare.indexOf('/') === bare.length - 1 ? bare.slice(0, -1) : bare;
}
