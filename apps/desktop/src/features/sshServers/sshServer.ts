import type {
  ProxyServer,
  SshPresentedHostKey,
  SshServer,
  SshServerActivity,
  SshTestResult,
} from '@/ipc/types';
import type { StatusTone } from '@/ui/StatusDot';

/** The daemon's rule for names: 1–64 of `A-Z a-z 0-9 . _ -`. */
const NAME = /^[A-Za-z0-9._-]{1,64}$/;
const CONTROL_OR_SPACE = /[\s\p{Cc}]/u;

export const MAX_NOTE_CHARS = 500;
export const DEFAULT_SSH_PORT = 22;

export function isValidSshName(name: string): boolean {
  return NAME.test(name);
}

export function isValidSshUser(user: string): boolean {
  return user.length >= 1 && [...user].length <= 64 && !CONTROL_OR_SPACE.test(user);
}

/** `ssh -p 2222 deploy@example.com`; the port is left out when it is 22. */
export function sshCommand(server: Pick<SshServer, 'host' | 'port' | 'user'>): string {
  const port = server.port === DEFAULT_SSH_PORT ? '' : `-p ${server.port} `;
  return `ssh ${port}${server.user}@${server.host}`;
}

/** `deploy@example.com:22`, with IPv6 hosts in brackets. */
export function sshAddress(server: Pick<SshServer, 'host' | 'port' | 'user'>): string {
  const host = server.host.includes(':') ? `[${server.host}]` : server.host;
  return `${server.user}@${host}:${server.port}`;
}

/** The jump server's or proxy's name the server connects through; null when direct. */
export function routeName(
  server: Pick<SshServer, 'route'>,
  servers: readonly SshServer[],
  proxies: readonly ProxyServer[],
): string | null {
  const { route } = server;
  if (route.kind === 'jump') return servers.find((other) => other.id === route.via)?.name ?? null;
  if (route.kind === 'proxy')
    return proxies.find((proxy) => proxy.id === route.proxy)?.name ?? null;
  return null;
}

/** The servers that connect through `id` as their jump server. */
export function jumpersOf(id: string, servers: readonly SshServer[]): SshServer[] {
  return servers.filter((server) => server.route.kind === 'jump' && server.route.via === id);
}

export type SshServerState = 'connected' | 'idle' | 'untrusted' | 'changed';

export const STATE_TONES: Readonly<Record<SshServerState, StatusTone>> = {
  connected: 'ok',
  idle: 'off',
  untrusted: 'warn',
  changed: 'warn',
};

/**
 * What the row's dot says: a key nobody trusted yet, or one the last test found changed, comes
 * before whether the server is in use.
 */
export function serverState(
  server: Pick<SshServer, 'hostKey'>,
  activity: SshServerActivity | undefined,
  lastTest: SshTestResult | undefined,
): SshServerState {
  if (lastTest?.hostKey?.status === 'changed' && !lastTest.isOk) return 'changed';
  if (!server.hostKey) return 'untrusted';
  const busy =
    activity &&
    (activity.connections > 0 ||
      activity.jobs > 0 ||
      activity.transfers > 0 ||
      activity.terminals > 0 ||
      activity.forwards.length > 0);
  return busy ? 'connected' : 'idle';
}

/** Whether the server's name, address or note contains `query`, ignoring case. */
export function matchesQuery(server: SshServer, query: string): boolean {
  const wanted = query.trim().toLocaleLowerCase();
  if (!wanted) return true;
  return [server.name, server.host, `${server.user}@${server.host}`, server.note].some((field) =>
    field.toLocaleLowerCase().includes(wanted),
  );
}

/** `SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13` → `OpenSSH 9.6`. */
export function softwareOf(version: string | null): string | null {
  if (!version) return null;
  const match = /^SSH-[\d.]+-(\S+)/.exec(version.trim());
  const software = match?.[1];
  if (!software) return null;
  return software.replace('_', ' ').replace(/p\d+$/, '');
}

/** `ssh-ed25519` → `ED25519`, `ecdsa-sha2-nistp256` → `ECDSA P-256`, `rsa-sha2-512` → `RSA`. */
export function algorithmLabel(algorithm: string): string {
  const ecdsa = /^ecdsa-sha2-nistp(\d+)$/.exec(algorithm);
  if (ecdsa) return `ECDSA P-${ecdsa[1]}`;
  if (/ed25519/.test(algorithm)) return 'ED25519';
  if (/rsa/.test(algorithm)) return 'RSA';
  if (/ed448/.test(algorithm)) return 'ED448';
  return algorithm.toUpperCase();
}

/** A host key the person still has to decide on, unless it is the one they just accepted. */
export function pendingHostKey(
  result: SshTestResult | null | undefined,
  accepted: string | null,
): SshPresentedHostKey | null {
  const shown = result?.hostKey;
  if (!shown || shown.status === 'trusted' || shown.key === accepted || result?.isOk) return null;
  return shown;
}

/** What a sorted, comparable list of account ids is, to tell whether access changed. */
export function sameAccounts(a: readonly string[], b: readonly string[]): boolean {
  if (a.length !== b.length) return false;
  const set = new Set(a);
  return b.every((id) => set.has(id));
}
