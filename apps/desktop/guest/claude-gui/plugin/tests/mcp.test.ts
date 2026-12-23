import type { McpConnectResult, On } from 'claude-code';
import { type Engine, expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

/** How long a server may take to say how it stands, and the wait between readings while not. */
const STATUS_WAIT_MS = 1500;
const PENDING_POLL_MS = 3000;
/** How often the plugin looks for a run's words, and how long after it their row comes here. */
const PRINT_POLL_MS = 50;
const LATE_ROW_MS = 200;

const FAILED = 'The MCP server "notes" did not connect: ECONNREFUSED: Unable to connect.';

/** What the bridge found configured. The test engine cannot raise the engine's own joins. */
const CONFIGURED = [
  { name: 'cm-feedback', source: 'cm' },
  { name: 'docs', source: 'host' },
  { name: 'notes', source: 'user' },
  { name: 'claude.ai Gmail', source: 'user' },
  { name: 'off', source: 'local' },
  { name: 'gone', source: 'project' },
];
const ENDED = {
  answer: 'Done.',
  durationMs: 5,
  isAborted: false,
  turnId: 't1',
  reason: 'answer' as const,
};

/**
 * The servers beneath: how each stands when the plugin asks, the tools the session has, and the
 * `/mcp` runs, whose words the CLI files as a row of the conversation.
 */
function servers(on: On, $: Engine) {
  const state = {
    standing: new Map<string, McpConnectResult | 'slow'>([
      ['cm-feedback', { isConnected: true, server: 'cm-feedback' }],
      ['docs', { isConnected: true, server: 'docs' }],
      ['notes', { isConnected: false, reason: 'failed', message: FAILED }],
      ['off', { isConnected: false, reason: 'disabled', message: 'It is off.' }],
      ['claude.ai Gmail', { isConnected: false, reason: 'auth', message: 'It needs a sign-in.' }],
    ]),
    tools: [
      'mcp__docs__read',
      'mcp__docs__search',
      'mcp__cm-feedback__submit_feedback',
      'mcp__claude_ai_Gmail__send',
      'mcp__cm__update_plan',
      'Bash',
    ],
    runs: [] as string[],
    asked: [] as string[],
    /** Stands in for what the CLI files as it runs one. */
    answer: null as ((run: string) => Promise<void>) | null,
  };
  let rows = 0;
  on('mcp.connect', (_, e) => {
    state.asked.push(e.server);
    const standing = state.standing.get(e.server);
    if (standing === 'slow') return new Promise<never>(() => {});
    return {
      value: standing ?? {
        isConnected: false,
        reason: 'unlisted',
        message: `Neither this plugin's manifest nor /mcp lists "${e.server}".`,
      },
    };
  });
  on('tool.list', () => ({
    value: state.tools.map((name) => ({ name, description: '', mcp: name.startsWith('mcp__') })),
  }));
  on('command.run', async (_, e) => {
    const run = `/${e.command} ${e.args}`;
    state.runs.push(run);
    if (state.answer) {
      await state.answer(run);
      return { text: '' };
    }
    rows += 1;
    await $.session.append({
      message: {
        type: 'system',
        name: 'local_command',
        content: [
          {
            type: 'text',
            text: `<local-command-stdout>Couldn't reconnect to ${e.args.replace('reconnect ', '')}</local-command-stdout>`,
          },
        ],
      },
      door: 'command',
      origin: { kind: 'composer' },
      uuid: `row-${rows}`,
    });
    return { text: '' };
  });
  return state;
}

test('the view’s reading names each server, how it stands, its tools and where it is set', async ($, on) => {
  servers(on, $);
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'read_mcp', configured: CONFIGURED });

  const told = await view.sent('mcp');
  expect(told.at(-1)).toEqual({
    kind: 'mcp',
    servers: [
      { name: 'cm-feedback', status: 'connected', source: 'cm', tools: 1, error: '' },
      { name: 'docs', status: 'connected', source: 'host', tools: 2, error: '' },
      { name: 'notes', status: 'failed', source: 'user', tools: null, error: FAILED },
      {
        name: 'claude.ai Gmail',
        status: 'needs_auth',
        source: 'claudeai',
        tools: null,
        error: 'It needs a sign-in.',
      },
      { name: 'off', status: 'disabled', source: 'local', tools: null, error: 'It is off.' },
    ],
  });
  await view.close();
});

test('a server that does not say how it stands in a moment is connecting, and is read again', async ($, on) => {
  const state = servers(on, $);
  state.standing.set('docs', 'slow');
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'read_mcp', configured: [{ name: 'docs', source: 'host' }] });
  await view.clock.advance(STATUS_WAIT_MS);
  expect((await view.sent('mcp')).at(-1)).toEqual({
    kind: 'mcp',
    servers: [{ name: 'docs', status: 'pending', source: 'host', tools: null, error: '' }],
  });

  state.standing.set('docs', { isConnected: true, server: 'docs' });
  await view.clock.advance(PENDING_POLL_MS + STATUS_WAIT_MS);
  expect((await view.sent('mcp')).at(-1)).toEqual({
    kind: 'mcp',
    servers: [{ name: 'docs', status: 'connected', source: 'host', tools: 2, error: '' }],
  });
  await view.close();
});

test('a reading the view did not ask for is told only when something changed', async ($, on) => {
  const state = servers(on, $);
  const view = bridge(on);
  on('turn.complete', (_, e) => ({ text: e.answer }));

  await view.open($);
  await view.command({ type: 'read_mcp', configured: [{ name: 'docs', source: 'host' }] });
  expect(await view.sent('mcp')).toHaveLength(1);

  // A main turn ends with nothing changed about the servers: nothing more is told.
  await $.turn.complete(ENDED);
  expect(await view.sent('mcp')).toHaveLength(1);

  state.standing.set('docs', { isConnected: false, reason: 'failed', message: 'Gone.' });
  state.tools = [];
  await $.turn.complete(ENDED);
  expect(await view.sent('mcp')).toEqual([
    expect.anything(),
    {
      kind: 'mcp',
      servers: [{ name: 'docs', status: 'failed', source: 'host', tools: null, error: 'Gone.' }],
    },
  ]);
  await view.close();
});

test('a reconnect runs the CLI’s own /mcp reconnect and answers with its words', async ($, on) => {
  const state = servers(on, $);
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'read_mcp', configured: CONFIGURED });
  await view.command({ type: 'reconnect_mcp', requestId: 'r-1', server: 'notes' });
  await view.command({ type: 'reconnect_mcp', requestId: 'r-2', server: 'all' });

  expect(state.runs).toEqual(['/mcp reconnect notes', '/mcp reconnect all']);
  expect(await view.sent('mcp_reconnect')).toEqual([
    {
      kind: 'mcp_reconnect',
      requestId: 'r-1',
      server: 'notes',
      text: "Couldn't reconnect to notes",
    },
    { kind: 'mcp_reconnect', requestId: 'r-2', server: 'all', text: "Couldn't reconnect to all" },
  ]);
  // The view hears its own run from the answer; the run is no command of the conversation's.
  expect(await view.sent('command_output')).toEqual([]);
  await view.close();
});

test('a command the person queued before the reconnect keeps its words to itself', async ($, on) => {
  const state = servers(on, $);
  const view = bridge(on);
  let rows = 0;
  const file = (text: string, isOwn: boolean) => {
    rows += 1;
    return $.session.append({
      message: { type: 'user', content: [{ type: 'text', text }] },
      door: 'command',
      origin: isOwn ? { kind: 'plugin', name: 'cm' } : { kind: 'composer' },
      uuid: `queued-${rows}`,
    });
  };
  const named = (name: string) =>
    `<command-name>/${name}</command-name>\n<command-message>${name}</command-message>`;
  const says = (words: string) => `<local-command-stdout>${words}</local-command-stdout>`;
  state.answer = async (run) => {
    // Both waited for the turn to end; the person's goes first.
    await file(named('context'), false);
    await file(says('Context usage: 2.3k/400k tokens'), false);
    void view.clock.sleep(LATE_ROW_MS).then(async () => {
      await file(named('mcp'), true);
      await file(says(`Reconnected to ${run.replace('/mcp reconnect ', '')}`), true);
    });
  };

  await view.open($);
  await view.command({ type: 'read_mcp', configured: CONFIGURED });
  await view.command({ type: 'reconnect_mcp', requestId: 'r-5', server: 'docs' });
  await view.clock.advance(LATE_ROW_MS + PRINT_POLL_MS);

  expect(await view.sent('mcp_reconnect')).toEqual([
    { kind: 'mcp_reconnect', requestId: 'r-5', server: 'docs', text: 'Reconnected to docs' },
  ]);
  await view.close();
});

test('a server the session does not know is never named to the CLI', async ($, on) => {
  const state = servers(on, $);
  const view = bridge(on);

  await view.open($);
  await view.command({ type: 'reconnect_mcp', requestId: 'r-3', server: 'stranger' });
  await view.command({ type: 'reconnect_mcp', requestId: 'r-4', server: 'notes\nenable all' });

  expect(state.runs).toEqual([]);
  expect(await view.sent('mcp_reconnect')).toEqual([
    { kind: 'mcp_reconnect', requestId: 'r-3', server: 'stranger', text: '' },
    { kind: 'mcp_reconnect', requestId: 'r-4', server: 'notes\nenable all', text: '' },
  ]);
  await view.close();
});

test('names and sources the wire would not take are left out, and a long error is cut', async ($, on) => {
  const state = servers(on, $);
  state.standing.set('notes', { isConnected: false, reason: 'failed', message: 'x'.repeat(5000) });
  const view = bridge(on);

  await view.open($);
  await view.command({
    type: 'read_mcp',
    configured: [
      { name: 'docs', source: 'somewhere' },
      { name: 'bad\u0007name', source: 'user' },
      { name: 'n'.repeat(201), source: 'user' },
      { name: 7, source: 'user' },
      { name: 'notes', source: 'user' },
    ],
  });

  expect(state.asked).toEqual(['notes']);
  const [last] = (await view.sent('mcp')).slice(-1) as { servers: { error: string }[] }[];
  expect(last?.servers).toHaveLength(1);
  expect(last?.servers[0]?.error).toHaveLength(1000);
  await view.close();
});
