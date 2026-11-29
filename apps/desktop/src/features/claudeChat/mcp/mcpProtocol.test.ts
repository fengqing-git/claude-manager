import { describe, expect, it } from 'vitest';
import { parseBridgeLine } from '../protocol';

function event(raw: unknown) {
  const message = parseBridgeLine(JSON.stringify({ type: 'event', event: raw }));
  return message?.type === 'event' ? message.event : null;
}

const GOOD = { name: 'github', status: 'connected', source: 'user', tools: 41, error: '' };

describe('what the plugin says of the MCP servers', () => {
  it('takes each server as the plugin names it', () => {
    expect(
      event({
        kind: 'mcp',
        servers: [
          GOOD,
          {
            name: 'claude.ai Gmail',
            status: 'needs_auth',
            source: 'claudeai',
            tools: null,
            error: 'Sign in.',
          },
          {
            name: 'plugin:kit:search',
            status: 'pending',
            source: 'plugin',
            tools: null,
            error: '',
          },
        ],
      }),
    ).toEqual({
      kind: 'mcp',
      servers: [
        GOOD,
        {
          name: 'claude.ai Gmail',
          status: 'needs_auth',
          source: 'claudeai',
          tools: null,
          error: 'Sign in.',
        },
        { name: 'plugin:kit:search', status: 'pending', source: 'plugin', tools: null, error: '' },
      ],
    });
  });

  it('drops a server whose name or status is not as agreed, and a name said twice', () => {
    const parsed = event({
      kind: 'mcp',
      servers: [
        { ...GOOD, name: '' },
        { ...GOOD, name: 'n'.repeat(201) },
        { ...GOOD, name: 'bad\u001bname' },
        { ...GOOD, name: 7 },
        { ...GOOD, status: 'connecting' },
        GOOD,
        { ...GOOD, tools: 3 },
        'github',
        null,
      ],
    });
    expect(parsed).toEqual({ kind: 'mcp', servers: [GOOD] });
  });

  it('reads an unknown source as none, and counts tools only of a connected server', () => {
    const parsed = event({
      kind: 'mcp',
      servers: [
        { ...GOOD, name: 'a', source: 'somewhere' },
        { ...GOOD, name: 'b', tools: -1 },
        { ...GOOD, name: 'c', tools: 1.5 },
        { ...GOOD, name: 'd', status: 'failed', tools: 9, error: 'x'.repeat(5000) },
      ],
    });
    expect(parsed?.kind === 'mcp' && parsed.servers).toEqual([
      { ...GOOD, name: 'a', source: null },
      { ...GOOD, name: 'b', tools: null },
      { ...GOOD, name: 'c', tools: null },
      { ...GOOD, name: 'd', status: 'failed', tools: null, error: 'x'.repeat(1000) },
    ]);
  });

  it('keeps at most 64 servers, and a list that is no list is no event', () => {
    const many = Array.from({ length: 80 }, (_, index) => ({ ...GOOD, name: `s${index}` }));
    const parsed = event({ kind: 'mcp', servers: many });
    expect(parsed?.kind === 'mcp' && parsed.servers.length).toBe(64);
    expect(event({ kind: 'mcp', servers: {} })).toBeNull();
  });

  it('takes a reconnect’s answer only under a request id of the view’s', () => {
    expect(
      event({ kind: 'mcp_reconnect', requestId: 'c-1', server: 'github', text: 'Reconnected.' }),
    ).toEqual({ kind: 'mcp_reconnect', requestId: 'c-1', server: 'github', text: 'Reconnected.' });
    expect(
      event({ kind: 'mcp_reconnect', requestId: 'C 1', server: 'github', text: '' }),
    ).toBeNull();
    expect(event({ kind: 'mcp_reconnect', requestId: 'c-1', text: '' })).toBeNull();
    const long = event({
      kind: 'mcp_reconnect',
      requestId: 'c-2',
      server: 's',
      text: 'x'.repeat(900),
    });
    expect(long?.kind === 'mcp_reconnect' && long.text.length).toBe(300);
  });
});
