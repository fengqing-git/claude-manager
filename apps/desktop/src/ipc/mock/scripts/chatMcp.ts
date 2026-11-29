// The MCP servers of a chat tab's scripted session, as the plugin reads them: Claude Manager's own,
// one this computer shares, the person's own, and a few that need a look. `/mcp reconnect` brings
// back the one whose server came up meanwhile; the others stay as they were.
import { isRequestId } from './wireChecks';

/** How long the plugin takes to read the servers, and `/mcp reconnect` to answer. */
const READ_MS = 80;
const RECONNECT_MS = 900;

interface MockServer {
  name: string;
  status: string;
  source: string | null;
  tools: number | null;
  error: string;
}

export const MOCK_MCP_SERVERS: readonly MockServer[] = [
  { name: 'cm-feedback', status: 'connected', source: 'cm', tools: 1, error: '' },
  { name: 'chrome-devtools', status: 'connected', source: 'host', tools: 33, error: '' },
  { name: 'github', status: 'connected', source: 'user', tools: 41, error: '' },
  { name: 'context7', status: 'connected', source: 'project', tools: 2, error: '' },
  {
    name: 'postgres',
    status: 'failed',
    source: 'local',
    tools: null,
    error:
      'The MCP server "postgres" did not connect: MCP error -32000: Connection closed. ' +
      'stderr: Error: connect ECONNREFUSED 127.0.0.1:5432\n' +
      '    at TCPConnectWrap.afterConnect [as oncomplete] (node:net:1611:16) {\n' +
      "  errno: -111,\n  code: 'ECONNREFUSED',\n  syscall: 'connect',\n" +
      "  address: '127.0.0.1',\n  port: 5432\n}.",
  },
  {
    name: 'docs-search',
    status: 'failed',
    source: 'session',
    tools: null,
    error:
      'The MCP server "docs-search" did not connect: ECONNREFUSED: Unable to connect. ' +
      'Is the computer able to access the url?.',
  },
  {
    name: 'linear',
    status: 'needs_auth',
    source: 'user',
    tools: null,
    error: 'The MCP server "linear" needs authentication: sign in from /mcp.',
  },
  { name: 'figma', status: 'disabled', source: 'user', tools: null, error: '' },
];

export interface McpCommand {
  type: string;
  requestId?: unknown;
  server?: unknown;
}

export function createChatMcp(session: {
  event(value: unknown): void;
  schedule(milliseconds: number, task: () => void): void;
}) {
  const { event, schedule } = session;
  const servers = MOCK_MCP_SERVERS.map((server) => ({ ...server }));
  const tell = () => event({ kind: 'mcp', servers: servers.map((server) => ({ ...server })) });

  const reconnect = (requestId: string, name: string) => {
    const targets = servers.filter(
      (server) =>
        (name === 'all' || server.name === name) &&
        (server.status === 'failed' || server.status === 'needs_auth'),
    );
    schedule(RECONNECT_MS, () => {
      const words: string[] = [];
      for (const server of targets) {
        // The documentation server came back meanwhile; the database is still down.
        if (server.name === 'docs-search') {
          Object.assign(server, { status: 'connected', tools: 4, error: '' });
          words.push(`Reconnected to ${server.name}.`);
        } else {
          words.push(`Couldn't reconnect to ${server.name}`);
        }
      }
      event({ kind: 'mcp_reconnect', requestId, server: name, text: words.join('\n') });
      tell();
    });
  };

  return {
    answer(command: McpCommand): boolean {
      if (command.type === 'read_mcp') {
        schedule(READ_MS, tell);
        return true;
      }
      if (command.type === 'reconnect_mcp' && isRequestId(command.requestId)) {
        reconnect(command.requestId, typeof command.server === 'string' ? command.server : '');
        return true;
      }
      return false;
    },
  };
}
