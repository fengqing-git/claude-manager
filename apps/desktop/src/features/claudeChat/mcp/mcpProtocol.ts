// What the plugin says of the session's MCP servers (guest/claude-gui/plugin/hooks/mcp.ts). Like
// every other line from Linux it is untrusted: a server whose name or status is not as agreed is
// dropped, and what is left is only ever drawn as text.
import { isRecord } from '../wireValues';

const MAX_SERVERS = 64;
const MAX_NAME_CHARS = 200;
const MAX_ERROR_CHARS = 1000;
const MAX_REPLY_CHARS = 300;
const MAX_TOOLS = 100_000;
const REQUEST_ID = /^[0-9a-z-]{1,40}$/;
const CONTROL = /\p{Cc}/u;

export const MCP_STATUSES = [
  'failed',
  'needs_auth',
  'blocked',
  'unapproved',
  'pending',
  'connected',
  'disabled',
] as const;

export type McpStatus = (typeof MCP_STATUSES)[number];

/**
 * Where a server is set: Claude Manager's own (`cm`), one this computer shares through it
 * (`host`), Claude Code's scopes, `--mcp-config` (`session`), a plugin or a claude.ai connector.
 */
export type McpSource =
  | 'cm'
  | 'host'
  | 'user'
  | 'local'
  | 'project'
  | 'session'
  | 'plugin'
  | 'claudeai';

const SOURCES: readonly McpSource[] = [
  'cm',
  'host',
  'user',
  'local',
  'project',
  'session',
  'plugin',
  'claudeai',
];

export interface McpServerState {
  name: string;
  status: McpStatus;
  source: McpSource | null;
  /** How many tools a connected server gives the session; null otherwise. */
  tools: number | null;
  /** The CLI's own sentence for a server that is not connected; empty when it gave none. */
  error: string;
}

export type McpEvent =
  | { kind: 'mcp'; servers: McpServerState[] }
  /** What the CLI said to the view's `/mcp reconnect`; empty when it ran nothing. */
  | { kind: 'mcp_reconnect'; requestId: string; server: string; text: string };

function oneOf<T extends string>(value: unknown, allowed: readonly T[]): T | null {
  return allowed.find((item) => item === value) ?? null;
}

export function serverName(value: unknown): string | null {
  return typeof value === 'string' &&
    value.length > 0 &&
    value.length <= MAX_NAME_CHARS &&
    !CONTROL.test(value)
    ? value
    : null;
}

function parseServer(raw: unknown): McpServerState | null {
  if (!isRecord(raw)) return null;
  const name = serverName(raw.name);
  const status = oneOf(raw.status, MCP_STATUSES);
  if (name === null || status === null) return null;
  const tools =
    typeof raw.tools === 'number' &&
    Number.isSafeInteger(raw.tools) &&
    raw.tools >= 0 &&
    raw.tools <= MAX_TOOLS
      ? raw.tools
      : null;
  return {
    name,
    status,
    source: oneOf(raw.source, SOURCES),
    tools: status === 'connected' ? tools : null,
    error: typeof raw.error === 'string' ? raw.error.slice(0, MAX_ERROR_CHARS) : '',
  };
}

/** An `mcp` or `mcp_reconnect` event; null for anything else. Each server name comes once. */
export function parseMcpEvent(raw: Record<string, unknown>): McpEvent | null {
  if (raw.kind === 'mcp') {
    if (!Array.isArray(raw.servers)) return null;
    const seen = new Set<string>();
    const servers = raw.servers.slice(0, MAX_SERVERS).flatMap((item) => {
      const server = parseServer(item);
      if (server === null || seen.has(server.name)) return [];
      seen.add(server.name);
      return [server];
    });
    return { kind: 'mcp', servers };
  }
  if (raw.kind === 'mcp_reconnect') {
    const requestId = typeof raw.requestId === 'string' ? raw.requestId : '';
    if (!REQUEST_ID.test(requestId) || typeof raw.server !== 'string') return null;
    return {
      kind: 'mcp_reconnect',
      requestId,
      server: raw.server.slice(0, MAX_NAME_CHARS),
      text: typeof raw.text === 'string' ? raw.text.slice(0, MAX_REPLY_CHARS) : '',
    };
  }
  return null;
}
