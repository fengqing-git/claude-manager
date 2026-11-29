// How the usage panel lays out the session's MCP servers: what needs a look first, a count of each
// state, and the CLI's error without the words that repeat the row.
import { MCP_STATUSES, type McpServerState, type McpStatus } from './mcpProtocol';

const RANK: ReadonlyMap<McpStatus, number> = new Map(
  MCP_STATUSES.map((status, index) => [status, index]),
);

/** The summary's order: what works, then what needs a look, then what is off. */
const SUMMARY_ORDER: readonly McpStatus[] = [
  'connected',
  'failed',
  'needs_auth',
  'blocked',
  'unapproved',
  'pending',
  'disabled',
];

const PROBLEMS: ReadonlySet<McpStatus> = new Set(['failed', 'needs_auth', 'blocked', 'unapproved']);

/** What the CLI's own `/mcp reconnect` retries: a server that failed or waits on sign-in. */
const RECONNECTABLE: ReadonlySet<McpStatus> = new Set(['failed', 'needs_auth']);

/** Failures first, then what waits on someone, what connects, what works, and what is off. */
export function sortServers(servers: readonly McpServerState[]): McpServerState[] {
  return [...servers].sort(
    (a, b) =>
      (RANK.get(a.status) ?? 0) - (RANK.get(b.status) ?? 0) ||
      a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }),
  );
}

export function countByStatus(
  servers: readonly McpServerState[],
): { status: McpStatus; count: number }[] {
  return SUMMARY_ORDER.flatMap((status) => {
    const count = servers.filter((server) => server.status === status).length;
    return count > 0 ? [{ status, count }] : [];
  });
}

export function isProblem(status: McpStatus): boolean {
  return PROBLEMS.has(status);
}

export function canReconnect(status: McpStatus): boolean {
  return RECONNECTABLE.has(status);
}

/**
 * The CLI's sentence without its opening, which repeats the server's name the row shows
 * (`The MCP server "x" did not connect: `), and without the period it adds after the error's own.
 */
export function errorDetail(server: McpServerState): string {
  const opening = `The MCP server "${server.name}" did not connect: `;
  const detail = server.error.startsWith(opening)
    ? server.error.slice(opening.length)
    : server.error;
  return /[.?!]\.$/.test(detail) ? detail.slice(0, -1) : detail;
}
