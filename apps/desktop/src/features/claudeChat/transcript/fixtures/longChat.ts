// A conversation kept open for days, as its items and as the events of one more turn: tests of
// how much the transcript draws use it, and so does measuring it in the browser mock, where
// `useChatStore.getState().seedHistory(tabId, longChatItems(), false, false)` fills an open tab.
import type { ChatItem, ToolItem } from '../../chatModel';
import type { ChatEvent } from '../../protocol';

const START = Date.UTC(2026, 10, 20, 9);

const SHELL_LINES = Array.from(
  { length: 40 },
  (_, line) => `\u001b[32mok\u001b[0m test auth::refresh::case_${line} ... passed (${line * 3} ms)`,
).join('\n');

const PATCH_LINES = Array.from({ length: 30 }, (_, line) =>
  line % 3 === 0
    ? `-    let old_${line} = token.expires_at();`
    : `+    let new_${line} = token.expires_in() < 60;`,
);

const REPLY = [
  '## What changed',
  '',
  'The token is now refreshed **before** it expires, so the first request after the hour no longer fails. See `auth.rs` and [the docs](https://example.com/docs).',
  '',
  '- `refresh()` runs when fewer than 60 seconds are left',
  '- the session keeps the new token in memory',
  '- **tests** cover the edge right at expiry',
  '',
  '```rust',
  ...Array.from(
    { length: 16 },
    (_, line) => `    let step_${line} = refresh(token).await?; // line ${line}`,
  ),
  '```',
  '',
  '| File | Lines |',
  '| --- | --- |',
  '| src/auth.rs | +12 −3 |',
  '| src/session.rs | +4 −1 |',
].join('\n');

function tool(
  id: string,
  name: string,
  input: unknown,
  at: number,
  extra: Partial<ToolItem>,
): ToolItem {
  return {
    kind: 'tool',
    id,
    tool: name,
    input,
    state: 'done',
    output: '',
    startedAt: at,
    endedAt: at + 1200,
    ...extra,
  };
}

/** One finished turn: a prompt, thinking, looks, a command, an edit and a long Markdown reply. */
function turnItems(turn: number): ChatItem[] {
  const at = START + turn * 60_000;
  const key = `t${turn}`;
  return [
    {
      kind: 'user',
      id: `user-${key}`,
      text: `Turn ${turn}: please check why the session logs out after an hour and fix it.`,
      images: [],
    },
    {
      kind: 'thinking',
      id: `think-a-${key}`,
      text: 'Look at how auth.rs refreshes the token first. '.repeat(8),
      startedAt: at,
      endedAt: at + 900,
    },
    {
      kind: 'assistant',
      id: `text-a-${key}`,
      text: `Looking at the refresh flow for turn ${turn}.`,
    },
    tool(`read-a-${key}`, 'Read', { file_path: '/home/me/app/src/auth.rs' }, at, {
      output: 'fn refresh(token: Token) -> Result<Token> { … }',
    }),
    tool(`read-b-${key}`, 'Read', { file_path: '/home/me/app/src/session.rs' }, at, {
      output: 'pub struct Session { … }',
    }),
    tool(`grep-${key}`, 'Grep', { pattern: 'is_expired' }, at, { output: '3 matches' }),
    tool(
      `bash-${key}`,
      'Bash',
      { command: 'cargo test --package auth', description: 'Run the auth tests' },
      at,
      {
        output: SHELL_LINES,
        detail: {
          kind: 'bash',
          stdout: SHELL_LINES,
          stderr: '',
          isInterrupted: false,
          note: '',
          cutChars: 0,
        },
      },
    ),
    tool(
      `edit-${key}`,
      'Edit',
      {
        file_path: '/home/me/app/src/auth.rs',
        old_string: 'if token.is_expired() {',
        new_string: 'if token.expires_in() < 60 {',
      },
      at,
      {
        output: 'Updated',
        detail: {
          kind: 'patch',
          path: '/home/me/app/src/auth.rs',
          hunks: [{ oldStart: 10, oldLines: 10, newStart: 10, newLines: 20, lines: PATCH_LINES }],
          isNewFile: false,
          cutLines: 0,
        },
      },
    ),
    {
      kind: 'thinking',
      id: `think-b-${key}`,
      text: 'The tests pass; now explain the change. '.repeat(6),
      startedAt: at + 5000,
      endedAt: at + 5600,
    },
    { kind: 'assistant', id: `text-b-${key}`, text: REPLY },
    {
      kind: 'turn_summary',
      id: `summary-${key}`,
      files: 1,
      durationMs: 42_000,
      tokens: { input: 1200, output: 3400, cacheRead: 52_000, cacheWrite: 800 },
      costUsd: 0.21,
    },
  ];
}

/** `count` items of finished turns, oldest first, the same on every call. */
export function longChatItems(count = 2000): ChatItem[] {
  const items: ChatItem[] = [];
  for (let turn = 0; items.length < count; turn += 1) items.push(...turnItems(turn));
  return items.slice(-count);
}

/** The events of one more turn that streams its reply in `chunks` pieces, between two calls. */
export function streamedTurnEvents(turn: string, chunks: number): ChatEvent[] {
  const events: ChatEvent[] = [
    { kind: 'user', text: `Turn ${turn}: keep going.`, origin: 'chat', images: 0 },
    { kind: 'turn_start', turn },
    {
      kind: 'tool_start',
      id: `live-read-${turn}`,
      tool: 'Read',
      input: { file_path: '/home/me/app/src/auth.rs' },
      agent: null,
    },
  ];
  events.push({
    kind: 'tool_end',
    id: `live-read-${turn}`,
    isError: false,
    text: 'fn refresh() {}',
    agent: null,
    task: null,
    worktree: null,
  });
  for (let chunk = 0; chunk < chunks; chunk += 1) {
    const text =
      chunk % 12 === 11 ? '\n\n- one more point with `code` and **bold** words\n' : `word${chunk} `;
    events.push({ kind: 'text', turn, block: '0', text });
  }
  return events;
}
