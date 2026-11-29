import type { McpServer, McpTransport } from '@/ipc/types';
import { tildePath } from '@/lib/paths';

export type TransportKind = 'stdio' | 'http' | 'sse';

export interface TransportView {
  kind: TransportKind;
  /** The command line it runs, with the home folder as `~`, or the URL it connects to. */
  target: string;
  /** Names of the secrets it is given: environment variables or headers. Never their values. */
  secretNames: string[];
}

/** One argument as a shell would need it typed: quoted when it has spaces or quotes. */
function quote(argument: string): string {
  if (argument !== '' && !/[\s"']/.test(argument)) return argument;
  return argument.includes('"') && !argument.includes("'") ? `'${argument}'` : `"${argument}"`;
}

/** A command and its arguments on one line, so `splitArguments` reads them back the same. */
export function commandLine(command: string, args: readonly string[]): string {
  return [command, ...args].map(quote).join(' ');
}

/**
 * Arguments typed on one line: spaces separate them, and single or double quotes keep spaces
 * inside one. Backslashes are plain characters, so Windows paths need no escaping. Returns
 * null while a quote is left open.
 */
export function splitArguments(text: string): string[] | null {
  const args: string[] = [];
  let current = '';
  let hasCurrent = false;
  let quoteMark: string | null = null;
  for (const character of text) {
    if (quoteMark) {
      if (character === quoteMark) quoteMark = null;
      else current += character;
    } else if (character === '"' || character === "'") {
      quoteMark = character;
      hasCurrent = true;
    } else if (/\s/.test(character)) {
      if (hasCurrent) args.push(current);
      current = '';
      hasCurrent = false;
    } else {
      current += character;
      hasCurrent = true;
    }
  }
  if (quoteMark) return null;
  if (hasCurrent) args.push(current);
  return args;
}

export function describeTransport(transport: McpTransport): TransportView {
  if ('stdio' in transport) {
    const { command, args, envNames } = transport.stdio;
    const shown = [command, ...args].map(tildePath);
    return {
      kind: 'stdio',
      target: commandLine(shown[0] ?? command, shown.slice(1)),
      secretNames: envNames,
    };
  }
  if ('http' in transport) {
    return { kind: 'http', target: transport.http.url, secretNames: transport.http.headerNames };
  }
  return { kind: 'sse', target: transport.sse.url, secretNames: transport.sse.headerNames };
}

/** The project folder of a server configured for one project in Claude Code. */
export function projectPath(server: McpServer): string | null {
  if (typeof server.source !== 'object') return null;
  return 'vm' in server.source ? server.source.vm.path : server.source.claudeProject.path;
}

export function vmSource(server: McpServer) {
  return typeof server.source === 'object' && 'vm' in server.source ? server.source.vm : null;
}

export function isManual(server: McpServer): boolean {
  return server.source === 'manual';
}

export function isHostControl(server: McpServer): boolean {
  return server.source === 'builtIn' && server.id === 'builtin:hostctl';
}

export function isChromeDevtools(server: McpServer): boolean {
  return server.source === 'builtIn' && server.id === 'builtin:chrome-devtools';
}

/** `cm-feedback`: Claude reports Claude Manager's own problems to its team. On by default. */
export function isClaudeFeedback(server: McpServer): boolean {
  return server.source === 'builtIn' && server.id === 'builtin:feedback';
}

/** `cm-pages`: Claude publishes web pages as share links. On by default. */
export function isClaudePages(server: McpServer): boolean {
  return server.source === 'builtIn' && server.id === 'builtin:pages';
}

/** Accounts can't use it as configured. A stale VM server is only out of date, not broken. */
export function hasProblem(server: McpServer): boolean {
  return Boolean(server.problem) && !server.isStale;
}

export function isEnabledFor(server: McpServer, instance: string): boolean {
  const vm = vmSource(server);
  return (!vm || vm.instance === instance) && !server.disabledFor.includes(instance);
}

function sourceOrder(server: McpServer): number {
  if (server.source === 'claudeUser') return 0;
  if (vmSource(server)) return 3;
  return server.source === 'manual' ? 2 : 1;
}

/** Problems first, then host sources and account-local sources, with stable ties. */
export function sortServers(servers: readonly McpServer[]): McpServer[] {
  return [...servers].sort(
    (a, b) =>
      Number(hasProblem(b)) - Number(hasProblem(a)) ||
      sourceOrder(a) - sourceOrder(b) ||
      a.name.localeCompare(b.name) ||
      a.id.localeCompare(b.id),
  );
}

// How the daemon routes a URL (`classify` in crates/cm-daemon/src/mcp/route.rs), so the add
// sheet can say what will happen before the server exists. Keep the two in step.

/** Names that only mean something on this computer or its local network. */
const LOCAL_SUFFIXES = ['.localhost', '.local', '.lan', '.home.arpa', '.internal'];

function isLocalName(host: string): boolean {
  const name = host.replace(/\.+$/, '').toLowerCase();
  return (
    name === 'localhost' ||
    !name.includes('.') ||
    LOCAL_SUFFIXES.some((suffix) => name.endsWith(suffix))
  );
}

function isLocalV4([first = 0, second = 0, third = 0, fourth = 0]: number[]): boolean {
  return (
    first === 127 ||
    first === 10 ||
    (first === 172 && second >= 16 && second < 32) ||
    (first === 192 && second === 168) ||
    (first === 169 && second === 254) ||
    first + second + third + fourth === 0 ||
    (first === 100 && second >= 64 && second < 128)
  );
}

/** The eight groups of an address as URL writes it: lowercase hex, `::` at most once. */
function v6Groups(address: string): number[] {
  const [head = '', tail] = address.split('::');
  const parse = (part: string) =>
    part ? part.split(':').map((group) => Number.parseInt(group, 16)) : [];
  const front = parse(head);
  const back = tail === undefined ? [] : parse(tail);
  return [...front, ...new Array<number>(8 - front.length - back.length).fill(0), ...back];
}

function isLocalV6(groups: number[]): boolean {
  const first = groups[0] ?? 0;
  const zeroUpTo = (count: number) => groups.slice(0, count).every((group) => group === 0);
  const last = groups[7] ?? 0;
  const mapped = zeroUpTo(5) && groups[5] === 0xffff;
  return (
    (zeroUpTo(7) && (last === 1 || last === 0)) ||
    (first & 0xfe00) === 0xfc00 ||
    (first & 0xffc0) === 0xfe80 ||
    (mapped && isLocalV4([(groups[6] ?? 0) >> 8, (groups[6] ?? 0) & 0xff, last >> 8, last & 0xff]))
  );
}

/**
 * `forwarded` when the URL is on this computer or its local network, so Claude Manager relays
 * it; `direct` when the account reaches it through its own proxy; null until it is a URL.
 */
export function routeOfUrl(text: string): 'forwarded' | 'direct' | null {
  let url: URL;
  try {
    url = new URL(text.trim());
  } catch {
    return null;
  }
  if ((url.protocol !== 'http:' && url.protocol !== 'https:') || url.hostname === '') return null;
  const host = url.hostname;
  let isLocal: boolean;
  if (host.startsWith('[')) isLocal = isLocalV6(v6Groups(host.slice(1, -1)));
  else if (/^\d+\.\d+\.\d+\.\d+$/.test(host)) isLocal = isLocalV4(host.split('.').map(Number));
  else isLocal = isLocalName(host);
  return isLocal ? 'forwarded' : 'direct';
}

const HOME_DIRECTORY = /^(?:\/home\/[^/]+|\/Users\/[^/]+|\/root)(?=\/|$)/;
const MARKETPLACE = /\/\.claude\/plugins\/marketplaces\/([^/]+)/;

/**
 * A path short enough for one line: the home folder as `~`, and only its first part and last
 * two when longer, with `…` between. The sheet shows it whole.
 */
export function shortPath(path: string): string {
  const tilde = path.replace(HOME_DIRECTORY, '~');
  const parts = tilde.split('/').filter(Boolean);
  if (parts.length <= 3) return tilde;
  const head = tilde.startsWith('/') ? `/${parts[0]}` : parts[0];
  return `${head}/…/${parts.slice(-2).join('/')}`;
}

/** The marketplace a Claude Code plugin's server came from, when the path is a plugin's. */
export function pluginMarketplace(path: string | null): string | null {
  return path ? (MARKETPLACE.exec(path)?.[1] ?? null) : null;
}

export interface AccountServers<A> {
  account: A;
  servers: McpServer[];
}

/**
 * This computer's servers on their own, and each account's Linux servers under that account,
 * in the accounts' order. Servers of accounts that are gone are left out.
 */
export function groupServers<A extends { instance: { id: string } }>(
  servers: readonly McpServer[],
  accounts: readonly A[],
): { host: McpServer[]; byAccount: AccountServers<A>[] } {
  const host = servers.filter((server) => !vmSource(server));
  const byAccount = accounts.flatMap((account) => {
    const own = servers.filter((server) => vmSource(server)?.instance === account.instance.id);
    return own.length > 0 ? [{ account, servers: own }] : [];
  });
  return { host, byAccount };
}
