// Test support for the scripted chat bridge: opens a chat tab on the mock the way the app does,
// and spells out what the script's turns say, so each test can name the whole exchange.
import { expect, vi } from 'vitest';
import { parseBridgeLine } from '@/features/claudeChat/protocol';
import { HOME, ids } from '../fixtures';
import type { MockConnection } from '../index';
import { NEXT_PROMPT } from './chatDefaultTurn';

export const CWD = `${HOME}/Developer/app`;

export const event = (value: object) => ({ type: 'event', event: value });

/** The bridge took the view's answer to request `id`: said once, before what comes of it. */
export const answered = (id: string, decision: string, label?: string) => ({
  type: 'answered',
  id,
  decision,
  ...(label ? { label } : {}),
});

/**
 * A main turn's end as the plugin sends it: with its duration, usage and cost, or with only its
 * duration when it was stopped or failed.
 */
export function turnEnd(turn: string, reason = 'answer', detail = '') {
  const tokens = expect.any(Number);
  const numbers =
    reason === 'answer'
      ? {
          durationMs: expect.any(Number),
          usage: { input: tokens, output: tokens, cacheRead: tokens, cacheWrite: tokens },
          costUsd: expect.any(Number),
        }
      : { durationMs: expect.any(Number) };
  return event({ kind: 'turn_end', turn, reason, detail, ...numbers });
}

/** What the plugin reports right after its hello: the directory the session is in. */
export const inFolder = (cwd: string = CWD) => event({ kind: 'cwd', cwd });

/** The arguments the app starts a tab's `claude` with, for the bridge that named `rendezvous`. */
export function claudeArgs(
  rendezvous: string,
  extra: readonly string[] = [],
  settings: Record<string, unknown> = {},
): string[] {
  const json = JSON.stringify({ ...settings, env: { CM_RENDEZVOUS: rendezvous } });
  return ['--plugin-dir', '/mock/plugin', '--settings', json, ...extra];
}

/**
 * Starts a tab's `claude` on the mock. `screen` is all it has printed, `exitCode` what it exited
 * with (null while it runs), and `write` types into it.
 */
export function startClaude(
  connection: MockConnection,
  args: readonly string[],
  instance: string = ids.work,
  cwd: string = CWD,
) {
  const decoder = new TextDecoder();
  let screen = '';
  let exitCode: number | null = null;
  const session = connection.client.attachTerminal(
    {
      instance,
      program: { claude: { args: [...args] } },
      cwd,
      tty: { cols: 100, rows: 30, term: 'xterm-256color' },
      env: { colorterm: 'truecolor', termProgram: 'ClaudeManager', termProgramVersion: '0.0.0' },
      origin: 'Claude Manager',
      clipboard: true,
    },
    {
      onEvent: (streamEvent) => {
        if ('exit' in streamEvent && 'code' in streamEvent.exit) exitCode = streamEvent.exit.code;
      },
      onData: (data) => {
        screen += decoder.decode(data);
      },
    },
  );
  return {
    screen: () => screen,
    exitCode: () => exitCode,
    write: (text: string) => session.write(text),
    close: () => session.close(),
  };
}

export interface ChatOptions {
  /** The folder the tab is in. */
  cwd?: string;
  /**
   * Starts the tab's `claude` the moment the bridge is ready, as the app does: these arguments
   * follow the app's own.
   */
  claude?: readonly string[];
  /** What the app adds to that `claude`'s `--settings`. */
  settings?: Record<string, unknown>;
}

/**
 * Opens a chat tab's bridge on an account. `take` lets time pass, then hands over what the bridge
 * said since the last call; `started` is what it said while opening. Needs fake timers.
 */
export async function openChat(
  connection: MockConnection,
  instance: string = ids.work,
  options: ChatOptions = {},
) {
  let received: unknown[] = [];
  let rendezvous = '';
  let claude: ReturnType<typeof startClaude> | null = null;
  const cwd = options.cwd ?? CWD;
  const decoder = new TextDecoder();
  const session = connection.client.attachTerminal(
    {
      instance,
      program: { shell: { argv: ['python3', '-I', '-c', ''] } },
      cwd,
      tty: null,
      env: { colorterm: null, termProgram: null, termProgramVersion: null },
      origin: 'Claude Manager',
      clipboard: false,
    },
    {
      onEvent: () => {},
      onData: (data) => {
        for (const line of decoder.decode(data).split('\n')) {
          if (!line) continue;
          const message = JSON.parse(line) as { type?: string; rendezvous?: string };
          received.push(message);
          if (message.type !== 'ready') continue;
          rendezvous = message.rendezvous ?? '';
          if (options.claude) {
            const args = claudeArgs(rendezvous, options.claude, options.settings);
            claude = startClaude(connection, args, instance, cwd);
          }
        }
      },
    },
  );
  const send = (command: object) => session.write(`${JSON.stringify(command)}\n`);
  const take = async (milliseconds = 0) => {
    await vi.advanceTimersByTimeAsync(milliseconds);
    const taken = received;
    received = [];
    return taken;
  };
  send({ type: 'init', token: 'token', session: 'session', files: {} });
  const started = await take(1000);
  return {
    send,
    take,
    started,
    /** The file the bridge told the tab's `claude` to meet it at. */
    rendezvous,
    /** The `claude` that `options.claude` started; null without it. */
    claude: claude as ReturnType<typeof startClaude> | null,
    close: () => session.close(),
  };
}

/** What the app's own parser makes of a message the bridge sent; null when it drops the line. */
export const parsed = (message: unknown) => parseBridgeLine(JSON.stringify(message));

let requests = 0;

/**
 * Sends a worktree command and hands back the bridge's answer to it, without its id, once
 * `milliseconds` have passed. The app must read every answer exactly as it was sent.
 */
export async function answerTo(
  chat: Pick<Awaited<ReturnType<typeof openChat>>, 'send' | 'take'>,
  command: object,
  milliseconds = 1000,
): Promise<Record<string, unknown> | undefined> {
  requests += 1;
  const requestId = `w-${requests}`;
  chat.send({ ...command, requestId });
  const answers = (await chat.take(milliseconds)) as Record<string, unknown>[];
  const answer = answers.find((message) => message.requestId === requestId);
  if (answer === undefined) return undefined;
  expect(parsed(answer)).toEqual(answer);
  return Object.fromEntries(Object.entries(answer).filter(([key]) => key !== 'requestId'));
}

const TEST_COMMAND = { command: 'cargo test --package auth', description: 'Run the tests' };

/** What the CLI offers with that request: the command let through from now on, in this project. */
export const TEST_SUGGESTION = {
  type: 'addRules',
  rules: [{ toolName: 'Bash', ruleContent: 'cargo test:*' }],
  behavior: 'allow',
  destination: 'localSettings',
};

/** The request for permission the view gets for the command a default prompt works up to. */
export function permissionRequest(turn: number) {
  return {
    type: 'permission',
    id: String(turn),
    kind: 'permission',
    tool: 'Bash',
    input: TEST_COMMAND,
    canRemember: true,
    suggestions: [TEST_SUGGESTION],
  };
}

/** What the turn of a default prompt says up to the command it needs permission for. */
export function working(turn: number, prompt: string): unknown[] {
  const id = `mock-turn-${turn}`;
  const search = { pattern: 'refresh_token' };
  return [
    event({ kind: 'turn_start', turn: id }),
    event({ kind: 'step', model: 'claude-opus-5-5', effort: 'xhigh' }),
    event({ kind: 'user_ref', ref: expect.any(String), text: prompt }),
    event({
      kind: 'thinking',
      turn: id,
      block: '0.0',
      text: '使用者說登入失敗，先看 auth.rs 的 token 更新邏輯。',
    }),
    event({ kind: 'text', turn: id, block: '0.1', text: '我先看看這個問題。' }),
    event({
      kind: 'plan',
      items: [
        { content: '找出登入失敗的原因', status: 'completed' },
        { content: '修正 token 更新邏輯', status: 'in_progress' },
        { content: '執行測試', status: 'pending' },
      ],
    }),
    event({
      kind: 'tool_start',
      id: 'tool-read',
      tool: 'Read',
      input: { file_path: `${CWD}/src/auth.rs` },
      agent: null,
    }),
    event({ kind: 'tool_start', id: 'tool-grep', tool: 'Grep', input: search, agent: null }),
    event({ kind: 'tool_end', id: 'tool-grep', isError: false, text: '3 matches', agent: null }),
    event({
      kind: 'tool_start',
      id: 'tool-agent',
      tool: 'Agent',
      input: { description: '找出所有 token 用法', prompt: '…' },
      agent: null,
    }),
    event({
      kind: 'agent_start',
      tool: 'tool-agent',
      agent: 'agent-1',
      description: '找出所有 token 用法',
      type: 'Explore',
      isBackground: false,
    }),
    event({ kind: 'agent_step', agent: 'agent-1', model: 'claude-haiku-5-5', effort: null }),
    event({ kind: 'tool_start', id: 'nested-1', tool: 'Grep', input: search, agent: 'agent-1' }),
    event({ kind: 'tokens', output: 1840 }),
    event({
      kind: 'tool_end',
      id: 'tool-read',
      isError: false,
      text: 'pub fn refresh() {…}',
      agent: null,
    }),
    event({
      kind: 'tool_end',
      id: 'nested-1',
      isError: false,
      text: '3 matches',
      agent: 'agent-1',
    }),
    event({ kind: 'agent_end', agent: 'agent-1', reason: 'answer', answer: 'Found 3 uses.' }),
    event({
      kind: 'tool_end',
      id: 'tool-agent',
      isError: false,
      text: 'Found 3 uses.',
      agent: null,
    }),
    event({
      kind: 'usage',
      context: { tokens: 42_800, window: 1_000_000, percent: 4 },
      rateLimits: [
        { kind: 'five_hour', percentUsed: 19, resetsAt: '2026-11-04T15:40:00.000Z' },
        { kind: 'seven_day', percentUsed: 62, resetsAt: '2026-11-07T11:00:00.000Z' },
      ],
      cost: { usd: 0.42 },
    }),
    event({
      kind: 'tool_start',
      id: 'tool-edit',
      tool: 'Edit',
      input: {
        file_path: `${CWD}/src/auth.rs`,
        old_string: 'if token.is_expired() {\n    return Err(Expired);\n}\n',
        new_string: 'if token.is_expired() {\n    token = refresh(token).await?;\n}\n',
      },
      agent: null,
    }),
    event({ kind: 'tool_end', id: 'tool-edit', isError: false, text: 'Updated', agent: null }),
    event({ kind: 'tool_start', id: 'tool-test', tool: 'Bash', input: TEST_COMMAND, agent: null }),
  ];
}

/** What the turn says once the command ran, or was kept from running for the reason `refusal`. */
export function concluding(turn: number, refusal?: string): unknown[] {
  const id = `mock-turn-${turn}`;
  const reply = (text: string) => event({ kind: 'text', turn: id, block: '1.0', text });
  return [
    event({
      kind: 'tool_end',
      id: 'tool-test',
      isError: refusal !== undefined,
      text: refusal ?? 'test result: ok. 42 passed; 0 failed',
      agent: null,
    }),
    event({
      kind: 'plan',
      items: [
        { content: '找出登入失敗的原因', status: 'completed' },
        { content: '修正 token 更新邏輯', status: 'completed' },
        { content: '執行測試', status: 'in_progress' },
      ],
    }),
    reply('登入失敗是因為 **token 過期**後沒有更新。我查了 `auth.rs`，修正方式如下：\n\n'),
    reply('```rust\nif token.is_expired() {\n    token = refresh(token).await?;\n}\n```\n\n'),
    reply('- 到期前 60 秒就先更新\n- 更新失敗時回到登入畫面\n'),
    turnEnd(id),
    event({ kind: 'suggestion', text: NEXT_PROMPT }),
  ];
}
