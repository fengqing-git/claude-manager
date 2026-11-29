import { describe, expect, it } from 'vitest';
import type { McpServerState, McpStatus } from './mcpProtocol';
import { canReconnect, countByStatus, errorDetail, sortServers } from './mcpView';

function server(name: string, status: McpStatus, error = ''): McpServerState {
  return { name, status, source: null, tools: status === 'connected' ? 1 : null, error };
}

describe('the MCP list', () => {
  it('puts failures first, then what waits on someone, what connects, what works, what is off', () => {
    const sorted = sortServers([
      server('zeta', 'connected'),
      server('off', 'disabled'),
      server('alpha', 'connected'),
      server('slow', 'pending'),
      server('Linear', 'needs_auth'),
      server('db', 'failed'),
      server('api', 'failed'),
      server('repo', 'unapproved'),
      server('corp', 'blocked'),
    ]);
    expect(sorted.map((item) => item.name)).toEqual([
      'api',
      'db',
      'Linear',
      'corp',
      'repo',
      'slow',
      'alpha',
      'zeta',
      'off',
    ]);
  });

  it('counts what works first, then what needs a look, and leaves out a state with none', () => {
    expect(
      countByStatus([
        server('a', 'failed'),
        server('b', 'connected'),
        server('c', 'connected'),
        server('d', 'disabled'),
      ]),
    ).toEqual([
      { status: 'connected', count: 2 },
      { status: 'failed', count: 1 },
      { status: 'disabled', count: 1 },
    ]);
    expect(countByStatus([])).toEqual([]);
  });

  it('offers a reconnect only where the CLI’s own retries one', () => {
    const statuses: McpStatus[] = [
      'failed',
      'needs_auth',
      'blocked',
      'unapproved',
      'pending',
      'connected',
      'disabled',
    ];
    expect(statuses.filter(canReconnect)).toEqual(['failed', 'needs_auth']);
  });

  it('shows the error without the words that repeat the row', () => {
    const refused = server(
      'docs',
      'failed',
      'The MCP server "docs" did not connect: ECONNREFUSED: Unable to connect. Is the computer able to access the url?.',
    );
    expect(errorDetail(refused)).toBe(
      'ECONNREFUSED: Unable to connect. Is the computer able to access the url?',
    );
    expect(errorDetail(server('docs', 'failed', 'Connection closed.'))).toBe('Connection closed.');
    // Another server's name in the opening is not this row's: the sentence stays whole.
    const other = 'The MCP server "api" did not connect: Connection closed.';
    expect(errorDetail(server('docs', 'failed', other))).toBe(other);
  });
});
