import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { offeredOptions, parseSuggestions } from '@/features/claudeChat/permission/suggestions';
import { parseToolDetail } from '@/features/claudeChat/toolDetail';
import { createMockConnection, type MockConnection } from '../index';
import { answered, CWD, event, openChat, parsed, turnEnd } from './chatHarness';
import { MIGRATION, MIGRATION_OUTPUT } from './permissionShowcase';
import { SMALL_PNG } from './toolDetails';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

type Message = { type: string; id?: string; event?: Record<string, unknown> } & Record<
  string,
  unknown
>;
type Chat = Awaited<ReturnType<typeof openChat>>;

const turnId = (turn: number) => `mock-turn-${turn}`;
const opening = (turn: number, prompt: string) => [
  event({ kind: 'turn_start', turn: turnId(turn) }),
  event({ kind: 'step', model: 'claude-opus-5-5', effort: 'xhigh' }),
  event({ kind: 'user_ref', ref: expect.any(String), text: prompt }),
];
const text = (turn: number, block: string, words: string) =>
  event({ kind: 'text', turn: turnId(turn), block, text: words });
const ended = (turn: number, reason = 'answer') => turnEnd(turnId(turn), reason);
const start = (id: string, tool: string, input: unknown) =>
  event({ kind: 'tool_start', id, tool, input, agent: null });
const end = (id: string, isError: boolean, words: string, detail?: object) =>
  event({ kind: 'tool_end', id, isError, text: words, agent: null, ...(detail ? { detail } : {}) });

/** Every message the app's own parser reads, and reads without losing what the mock sent. */
function expectParsed(messages: readonly unknown[]): void {
  for (const message of messages) {
    const read = parsed(message);
    expect(read, JSON.stringify(message).slice(0, 200)).not.toBeNull();
    const sent = message as Message;
    if (sent.event?.kind === 'tool_end' && sent.event.detail !== undefined) {
      const detail = parseToolDetail(sent.event.detail);
      expect(detail).not.toBeNull();
      expect((read as { event: { detail?: unknown } }).event.detail).toEqual(detail);
    }
    if (sent.type === 'permission') {
      const suggestions = parseSuggestions(sent.suggestions);
      expect(suggestions).not.toContain(null);
      expect((read as { suggestions: unknown }).suggestions).toEqual(suggestions);
    }
  }
}

const slowEdit = `${CWD}/src/auth.rs`;
const SLOW_TEST_OUTPUT =
  'running 42 tests\ntest result: ok. 42 passed; 0 failed; 0 ignored; finished in 2.04s';

/** The whole of the slow turn. */
function slowTurn(turn: number, prompt: string): unknown[] {
  const test = `tool-slow-test-${turn}`;
  const edit = `tool-slow-edit-${turn}`;
  return [
    ...opening(turn, prompt),
    event({
      kind: 'thinking',
      turn: turnId(turn),
      block: '0.0',
      text: '這件事要花一點時間，我一步一步來。',
    }),
    text(turn, '0.1', '我先跑一次完整的測試，看看現在的狀態。'),
    start(test, 'Bash', { command: 'cargo test --workspace', description: '跑完整測試' }),
    event({ kind: 'tokens', output: 240 }),
    event({ kind: 'tokens', output: 480 }),
    end(test, false, SLOW_TEST_OUTPUT, {
      kind: 'bash',
      stdout: SLOW_TEST_OUTPUT,
      stderr: '',
      interrupted: false,
      note: '',
      cut: 0,
    }),
    text(turn, '1.0', '測試都過了。接著改 `src/auth.rs`，'),
    text(turn, '1.0', '讓 token 在到期前就先更新。'),
    start(edit, 'Edit', {
      file_path: slowEdit,
      old_string: '    token.expires_at <= now',
      new_string: '    token.expires_at <= now + REFRESH_MARGIN',
    }),
    end(edit, false, `The file ${slowEdit} has been updated.`, {
      kind: 'patch',
      path: slowEdit,
      created: false,
      cut: 0,
      hunks: [
        {
          oldStart: 21,
          oldLines: 3,
          newStart: 21,
          newLines: 3,
          lines: [
            ' pub fn needs_refresh(token: &Token, now: u64) -> bool {',
            '-    token.expires_at <= now',
            '+    token.expires_at <= now + REFRESH_MARGIN',
            ' }',
          ],
        },
      ],
    }),
    text(turn, '2.0', '改好了：\n\n'),
    text(turn, '2.0', '- 到期前 60 秒就先更新\n'),
    text(turn, '2.0', '- 更新失敗時回到登入畫面\n'),
    text(turn, '2.0', '- 42 個測試全部通過\n\n'),
    text(turn, '2.0', '這一輪刻意放慢，方便試試排隊、收回、停止和立即送出。'),
    ended(turn),
  ];
}

const MIGRATION_INPUT = { command: MIGRATION, description: '遷移 tokens 資料表' };
const CONFIG = `${CWD}/config/auth.toml`;
const CONFIG_INPUT = {
  file_path: CONFIG,
  old_string: 'refresh_margin_secs = 0\nretry_limit = 1',
  new_string: 'refresh_margin_secs = 60\nretry_limit = 3',
};
const PYTHON_RULE = { toolName: 'Bash', ruleContent: 'python3:*' };
const MIGRATION_SUGGESTIONS = [
  { type: 'addRules', rules: [PYTHON_RULE], behavior: 'allow', destination: 'session' },
  { type: 'addRules', rules: [PYTHON_RULE], behavior: 'allow', destination: 'localSettings' },
];
const CONFIG_SUGGESTIONS = [{ type: 'setMode', mode: 'acceptEdits', destination: 'session' }];

const migrationCard = (turn: number) => ({
  type: 'permission',
  id: `${turn}-1`,
  kind: 'permission',
  tool: 'Bash',
  input: MIGRATION_INPUT,
  canRemember: true,
  suggestions: MIGRATION_SUGGESTIONS,
});
const configCard = (turn: number) => ({
  type: 'permission',
  id: `${turn}-2`,
  kind: 'permission',
  tool: 'Edit',
  input: CONFIG_INPUT,
  canRemember: true,
  suggestions: CONFIG_SUGGESTIONS,
});
const migrated = (turn: number) =>
  end(`tool-migration-${turn}`, false, MIGRATION_OUTPUT, {
    kind: 'bash',
    stdout: MIGRATION_OUTPUT,
    stderr: '',
    interrupted: false,
    note: '',
    cut: 0,
  });
const configured = (turn: number) =>
  end(`tool-config-${turn}`, false, `The file ${CONFIG} has been updated.`, {
    kind: 'patch',
    path: CONFIG,
    created: false,
    cut: 0,
    hunks: [
      {
        oldStart: 4,
        oldLines: 8,
        newStart: 4,
        newLines: 8,
        lines: [
          ' [token]',
          ' issuer = "https://auth.example.com"',
          ' lifetime_secs = 3600',
          '-refresh_margin_secs = 0',
          '-retry_limit = 1',
          '+refresh_margin_secs = 60',
          '+retry_limit = 3',
          ' ',
          ' [client]',
          ' timeout_secs = 10',
        ],
      },
    ],
  });

/** The permission turn up to the moment it waits: the calls start, then `cards` come up. */
function asking(turn: number, prompt: string, cards: readonly unknown[]): unknown[] {
  return [
    ...opening(turn, prompt),
    text(turn, '0.0', '這一步要跑一段資料遷移的腳本，也要改設定檔；兩件事都需要你同意。'),
    start(`tool-migration-${turn}`, 'Bash', MIGRATION_INPUT),
    start(`tool-config-${turn}`, 'Edit', CONFIG_INPUT),
    ...cards,
  ];
}

const summarised = (turn: number, words: string) => [text(turn, '1.0', words), ended(turn)];

describe('the mock’s slow turn', () => {
  it('works for twelve seconds, something new every second, and asks nothing', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '慢慢來' });
    const seen: unknown[] = [];
    for (let second = 1; second <= 12; second += 1) {
      const taken = await chat.take(1000);
      expect(taken.length, `second ${second}`).toBeGreaterThan(0);
      if (second < 12) expect(taken).not.toContainEqual(ended(1));
      seen.push(...taken);
    }
    expect(seen).toEqual(slowTurn(1, '慢慢來'));
    expectParsed(seen);
    expect(await chat.take(60_000)).toEqual([]);
  });

  it('answers to the English word in any case, before the older words', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: 'Go SLOW on this 錯誤' });
    expect(await chat.take(12_000)).toEqual(slowTurn(1, 'Go SLOW on this 錯誤'));
  });

  it('ends at once when stopped: what it still meant to do is dropped', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: 'slow' });
    const before = await chat.take(2000);
    expect(before.at(-1)).toEqual(event({ kind: 'tokens', output: 240 }));

    chat.send({ type: 'abort' });
    expect(await chat.take()).toEqual([ended(1, 'aborted')]);
    expect(await chat.take(60_000)).toEqual([]);

    chat.send({ type: 'abort' });
    expect(await chat.take(1000)).toEqual([]);
    chat.send({ type: 'submit', text: '慢' });
    expect(await chat.take(12_000)).toEqual(slowTurn(2, '慢'));
  });
});

describe('the mock’s tool showcase', () => {
  const summary = (messages: readonly unknown[]) =>
    messages.flatMap((message) => {
      const { event: value } = message as Message;
      if (value?.kind !== 'tool_start' && value?.kind !== 'tool_end') return [];
      const detail = (value.detail as { kind?: string } | undefined)?.kind;
      return [
        value.kind === 'tool_start'
          ? `start ${value.id} ${value.tool}`
          : `end ${value.id}${value.isError ? ' error' : ''}${detail ? ` ${detail}` : ''}`,
      ];
    });

  it('makes one call of each kind, each ended with what it gave back', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '看看工具' });
    const seen = (await chat.take(10_000)) as Message[];
    expect(seen.slice(0, 4)).toEqual([
      ...opening(1, '看看工具'),
      text(1, '0.0', '我把每一種工具都跑一次，讓你看看它們的樣子。'),
    ]);
    expect(summary(seen)).toEqual([
      'start tool-bash-1 Bash',
      'end tool-bash-1 bash',
      'start tool-bash-failed-1 Bash',
      'end tool-bash-failed-1 error',
      'start tool-edit-1 Edit',
      'end tool-edit-1 patch',
      'start tool-write-1 Write',
      'end tool-write-1 patch',
      'start tool-grep-1 Grep',
      'end tool-grep-1',
      'start tool-glob-1 Glob',
      'end tool-glob-1',
      'start tool-search-1 WebSearch',
      'end tool-search-1 sources',
      'start tool-fetch-1 WebFetch',
      'end tool-fetch-1 fetch',
      'start tool-read-image-1 Read',
      'end tool-read-image-1 image',
      'start tool-read-large-image-1 Read',
      'end tool-read-large-image-1 image',
    ]);
    expect(seen.slice(-2)).toEqual([
      text(1, '1.0', '以上就是每一種工具的樣子；clippy 那一步失敗是刻意的。'),
      ended(1),
    ]);
    expectParsed(seen);
    expect(await chat.take(60_000)).toEqual([]);

    const ends = new Map(
      seen
        .filter((message) => message.event?.kind === 'tool_end')
        .map((message) => [message.event?.id, message.event as Record<string, unknown>]),
    );
    const detailOf = (id: string) => ends.get(id)?.detail as Record<string, unknown>;

    const bash = detailOf('tool-bash-1');
    const stdout = bash.stdout as string;
    expect(stdout.split('\n').length).toBeGreaterThan(6);
    for (const style of ['1;32', '2', '3', '4', '32', '33', '91', '92', '94']) {
      expect(stdout).toContain(`\x1b[${style}m`);
    }
    expect(stdout).toContain('\x1b[2K');
    expect(stdout).toContain('\x1b]8;;');
    expect(bash.stderr).toBe('warning: unused variable: `retries`');
    expect(ends.get('tool-bash-failed-1')).not.toHaveProperty('detail');

    const patch = detailOf('tool-edit-1') as { hunks: { lines: string[] }[] } & Record<
      string,
      unknown
    >;
    expect(patch.created).toBe(false);
    expect(patch.hunks).toHaveLength(2);
    expect(patch.hunks.flatMap((hunk) => hunk.lines)).toHaveLength(60);
    expect(patch.hunks.map(({ lines: _lines, ...numbers }) => numbers)).toEqual([
      { oldStart: 38, oldLines: 15, newStart: 38, newLines: 23 },
      { oldStart: 112, oldLines: 15, newStart: 120, newLines: 23 },
    ]);
    const write = detailOf('tool-write-1') as { hunks: { lines: string[] }[]; created: boolean };
    expect(write.created).toBe(true);
    expect(write.hunks[0]?.lines.every((line) => line.startsWith('+'))).toBe(true);

    const textOf = (id: string) => String(ends.get(id)?.text ?? '');
    const grep = textOf('tool-grep-1');
    const files = new Set(grep.split('\n').map((line) => line.split(':')[0]));
    expect([...files]).toEqual([
      `${CWD}/src/auth.rs`,
      `${CWD}/src/session.rs`,
      `${CWD}/src/client.rs`,
    ]);
    expect(grep.split('\n').every((line) => /^\/\S+:\d+:/.test(line))).toBe(true);
    const glob = textOf('tool-glob-1').split('\n');
    expect(glob.every((line) => line.startsWith(`${CWD}/src/`) && line.endsWith('.rs'))).toBe(true);

    const sources = detailOf('tool-search-1').sources as { url: string }[];
    expect(sources).toHaveLength(4);
    expect(sources.every((source) => source.url.startsWith('https://'))).toBe(true);
    expect(detailOf('tool-fetch-1')).toEqual({
      kind: 'fetch',
      url: 'https://www.rfc-editor.org/rfc/rfc6749',
      code: 200,
      bytes: 18_234,
    });

    const image = detailOf('tool-read-image-1');
    expect(image).toEqual({ kind: 'image', mediaType: 'image/png', data: SMALL_PNG, bytes: 609 });
    expect(atob(SMALL_PNG).length).toBe(609);
    expect(atob(SMALL_PNG).slice(1, 4)).toBe('PNG');
    const large = detailOf('tool-read-large-image-1');
    expect(large).toEqual({ kind: 'image', mediaType: 'image/png', data: null, bytes: 1_204_331 });
    expect(large.bytes as number).toBeGreaterThan(384 * 1024);
  });

  it('answers to “tools” in English', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: 'Show me the Tools' });
    const seen = await chat.take(10_000);
    expect(summary(seen)).toHaveLength(20);
  });
});

describe('the mock’s two permission requests', () => {
  it('asks for both at once, each with the options the CLI offers', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '需要權限' });
    const seen = await chat.take(1000);
    expect(seen).toEqual(asking(1, '需要權限', [migrationCard(1), configCard(1)]));
    expectParsed(seen);
    expect(MIGRATION.split('\n')).toHaveLength(40);

    const [migration, config] = seen.slice(-2).map((card) => parsed(card)) as {
      suggestions: Parameters<typeof offeredOptions>[0];
    }[];
    expect(offeredOptions(migration?.suggestions ?? [])).toEqual([
      expect.objectContaining({ index: 0, kind: 'rule', scope: 'session' }),
      expect.objectContaining({ index: 1, kind: 'rule', scope: 'local' }),
    ]);
    expect(offeredOptions(config?.suggestions ?? [])).toEqual([
      expect.objectContaining({
        index: 0,
        kind: 'mode',
        scope: 'session',
        subjects: ['acceptEdits'],
      }),
    ]);
    expect(await chat.take(60_000)).toEqual([]);
  });

  it('runs each call once it is allowed, and goes on with a refusal as the call’s error', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: 'permission' });
    await chat.take(1000);

    chat.send({ type: 'answer', id: '1-1', decision: 'allow' });
    expect(await chat.take(1000)).toEqual([answered('1-1', 'allow'), migrated(1)]);
    chat.send({ type: 'answer', id: '1-2', decision: 'deny', message: '先不要改設定' });
    expect(await chat.take(1000)).toEqual([
      answered('1-2', 'deny'),
      end('tool-config-1', true, '先不要改設定'),
      ...summarised(1, '遷移完成了；設定檔先不改。'),
    ]);

    chat.send({ type: 'submit', text: '權限' });
    await chat.take(1000);
    chat.send({ type: 'answer', id: '2-2', decision: 'deny' });
    chat.send({ type: 'answer', id: '2-1', decision: 'deny' });
    expect(await chat.take(1000)).toEqual([
      answered('2-2', 'deny'),
      answered('2-1', 'deny'),
      end('tool-config-2', true, 'Declined in the chat view.'),
      end('tool-migration-2', true, 'Declined in the chat view.'),
      ...summarised(2, '好，兩件事都先不做。'),
    ]);
  });

  it('asks again for nothing the person let through with an option', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '權限' });
    await chat.take(1000);
    chat.send({ type: 'answer', id: '1-1', decision: 'allow', suggestion: 1 });
    chat.send({ type: 'answer', id: '1-2', decision: 'allow' });
    expect(await chat.take(1000)).toEqual([
      answered('1-1', 'allow'),
      answered('1-2', 'allow'),
      migrated(1),
      configured(1),
      ...summarised(
        1,
        '遷移完成：128 個 token 裡有 3 個快到期；設定也改成提前 60 秒更新、最多重試 3 次。',
      ),
    ]);

    // The rule covers the command; the edit, allowed once without an option, is asked again.
    chat.send({ type: 'submit', text: '權限' });
    expect(await chat.take(1000)).toEqual([...asking(2, '權限', [configCard(2)]), migrated(2)]);
    chat.send({ type: 'answer', id: '2-2', decision: 'allow', suggestion: 0 });
    await chat.take(1000);

    // Edits are accepted for the rest of the session now, so nothing is asked at all.
    chat.send({ type: 'submit', text: '權限' });
    expect(await chat.take(1000)).toEqual([
      ...asking(3, '權限', []),
      migrated(3),
      configured(3),
      ...summarised(
        3,
        '遷移完成：128 個 token 裡有 3 個快到期；設定也改成提前 60 秒更新、最多重試 3 次。',
      ),
    ]);
  });

  it('takes away both cards with the turn when the person stops it', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '權限' });
    await chat.take(1000);

    chat.send({ type: 'abort' });
    expect(await chat.take()).toEqual([
      { type: 'permission_cancel', id: '1-1', reason: 'aborted' },
      { type: 'permission_cancel', id: '1-2', reason: 'aborted' },
      ended(1, 'aborted'),
    ]);
    chat.send({ type: 'answer', id: '1-1', decision: 'allow' });
    expect(await chat.take(60_000)).toEqual([]);
  });

  it('asks in the terminal when the organization’s security plugin sends prompts there', async () => {
    connection.scenarios.organization('userTier');
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '權限' });
    expect(await chat.take(1000)).toEqual(asking(1, '權限', []));
    expect(await chat.take(1500)).toEqual([
      event({
        kind: 'attention',
        reason: 'permission',
        message: 'Claude needs your permission to use Bash',
        skipped: true,
      }),
      event({
        kind: 'attention',
        reason: 'permission',
        message: 'Claude needs your permission to use Edit',
        skipped: true,
      }),
    ]);
    connection.scenarios.answerInTerminal();
    expect(await chat.take(1000)).toEqual([
      migrated(1),
      configured(1),
      ...summarised(
        1,
        '遷移完成：128 個 token 裡有 3 個快到期；設定也改成提前 60 秒更新、最多重試 3 次。',
      ),
    ]);
  });
});

describe('the mock’s answers that name an option', () => {
  const ask = async (chat: Chat, turn: number) => {
    chat.send({ type: 'submit', text: '登入失敗' });
    const taken = (await chat.take(1000)) as Message[];
    return taken.some((message) => message.type === 'permission' && message.id === String(turn));
  };

  it('lets the default command through in later turns once its option was chosen', async () => {
    const chat = await openChat(connection);
    expect(await ask(chat, 1)).toBe(true);
    chat.send({ type: 'answer', id: '1', decision: 'allow', suggestion: 0 });
    await chat.take(1000);
    expect(await ask(chat, 2)).toBe(false);
    expect(await chat.take(1000)).toContainEqual(ended(2));
  });

  it('keeps every option of an allow for the rest of the session', async () => {
    const chat = await openChat(connection);
    await ask(chat, 1);
    chat.send({ type: 'answer', id: '1', decision: 'allow_session' });
    await chat.take(1000);
    expect(await ask(chat, 2)).toBe(false);
  });

  it('keeps nothing for an index the bridge would not pass on, or with a refusal', async () => {
    const chat = await openChat(connection);
    const answers = [
      { decision: 'allow', suggestion: 1 },
      { decision: 'allow', suggestion: 8 },
      { decision: 'allow', suggestion: -1 },
      { decision: 'allow', suggestion: '0' },
      { decision: 'allow', suggestion: true },
      { decision: 'allow', suggestion: 0.5 },
      { decision: 'deny', suggestion: 0 },
    ];
    for (const [index, answer] of answers.entries()) {
      expect(await ask(chat, index + 1)).toBe(true);
      chat.send({ type: 'answer', id: String(index + 1), ...answer });
      await chat.take(1000);
    }
    expect(await ask(chat, answers.length + 1)).toBe(true);
  });
});

describe('the mock’s dropped prompt', () => {
  it('answers the next submit with submit_failed and starts no turn, once', async () => {
    const chat = await openChat(connection);
    connection.scenarios.failNextSubmit();
    chat.send({ type: 'submit', text: '登入失敗' });
    const dropped = await chat.take(60_000);
    expect(dropped).toEqual([
      event({
        kind: 'notice',
        code: 'submit_failed',
        detail: 'A UserPromptSubmit hook blocked this prompt.',
      }),
    ]);
    expectParsed(dropped);

    chat.send({ type: 'submit', text: '排版' });
    expect(await chat.take(1000)).toContainEqual(ended(1));
  });
});

describe('the mock’s pasted images', () => {
  it('saves an image where the CLI can attach it, and refuses a bad one', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'image', id: 'a1b2', ext: 'PNG', data: SMALL_PNG });
    chat.send({ type: 'image', id: 'c3', ext: 'svg', data: SMALL_PNG });
    chat.send({ type: 'image', id: 'Bad/Id', ext: 'png', data: SMALL_PNG });
    chat.send({ type: 'image', id: 'd4', ext: 'png', data: 'not base64!' });
    const answers = await chat.take(1000);
    expect(answers).toEqual([
      {
        type: 'image_saved',
        id: 'a1b2',
        path: expect.stringMatching(/^\/home\/claude1\/\.cache\/cm\/s-[\w-]+-images\/a1b2\.png$/),
      },
      { type: 'image_failed', id: 'c3', reason: 'bad image request' },
      { type: 'image_failed', id: 'Bad/Id', reason: 'bad image request' },
      { type: 'image_failed', id: 'd4', reason: 'bad image size' },
    ]);
    expectParsed(answers);
  });
});

describe('the older turns, as the app’s own parser reads them', () => {
  it('offers one option for the default command: the rule, in the project’s local settings', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '登入失敗' });
    const seen = await chat.take(1000);
    expectParsed(seen);
    const card = parsed(seen.at(-1)) as { suggestions: Parameters<typeof offeredOptions>[0] };
    expect(offeredOptions(card.suggestions)).toEqual([
      {
        index: 0,
        kind: 'rule',
        scope: 'local',
        subjects: ['Bash(cargo test:*)'],
        file: '.claude/settings.local.json',
      },
    ]);
  });

  it('reads a plan’s call around its card, and its end once approved', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '計畫' });
    const asked = await chat.take(1000);
    chat.send({ type: 'answer', id: '1', decision: 'allow' });
    const after = await chat.take(1000);
    expectParsed([...asked, ...after]);
    expect(parsed(after[0])).toMatchObject({ type: 'answered', id: '1', decision: 'allow' });
    expect(parsed(after[1])).toMatchObject({
      type: 'event',
      event: { kind: 'tool_end', id: 'tool-plan-1', isError: false },
    });
  });
});

describe('the mock’s collaboration updates', () => {
  it('answers a [Collaboration update] briefly, though its closing note names the team tools', async () => {
    const chat = await openChat(connection);
    chat.send({
      type: 'submit',
      text: '[Collaboration update]\nTask t7k2a "Fix the form" — Personal finished.\n\n(Use the team tools to see the full report.)',
    });
    const turn = await chat.take(1000);
    expect(turn).toContainEqual(ended(1));
    const said = turn.flatMap((answer) => {
      const said = (answer as { event?: { kind?: string; text?: string } }).event;
      return said?.kind === 'text' && said.text ? [said.text] : [];
    });
    expect(said.join('')).toContain('協作對象已經完成');
    expect(said.join('')).not.toContain('我把每一種工具都跑一次');
  });
});
