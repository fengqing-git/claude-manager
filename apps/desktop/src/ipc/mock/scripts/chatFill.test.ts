import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '../index';
import {
  event,
  openChat,
  parsed,
  permissionRequest,
  type startClaude,
  working,
} from './chatHarness';
import { renderScreen } from './terminalScreen';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

type Claude = ReturnType<typeof startClaude>;
type Chat = Awaited<ReturnType<typeof openChat>>;

const paste = (text: string) => `\x1b[200~${text}\x1b[201~`;

/** The rows of the terminal's input box, the last box drawn, without its frame. */
function boxOf(claude: Claude): string[] {
  const rows = renderScreen(claude.screen());
  const top = rows.findLastIndex((row) => row.startsWith('╭'));
  const bottom = rows.findIndex((row, index) => index > top && row.startsWith('╰'));
  return rows.slice(top + 1, bottom).map((row) => row.slice(2, -1).trimEnd());
}

/** A chat tab with its `claude` running beside it, as the app opens one. */
async function chatWithClaude(): Promise<{ chat: Chat; claude: Claude }> {
  const chat = await openChat(connection, undefined, { claude: [] });
  await vi.advanceTimersByTimeAsync(500);
  await chat.take();
  return { chat, claude: chat.claude as Claude };
}

const filled = (requestId: string, refusal: string | null = null) =>
  event({ kind: 'prompt_filled', requestId, isFilled: refusal === null, refusal });

/** Fills the box and hands back the plugin's answer, checked against the app's own parser. */
async function fill(chat: Chat, requestId: string, text: string, mode = 'replace') {
  chat.send({ type: 'fill_prompt', requestId, text, mode });
  const answers = await chat.take(40);
  for (const answer of answers) expect(parsed(answer)).toEqual(answer);
  return answers;
}

describe('the mock plugin’s prompt.fill', () => {
  it('writes the box of the tab’s claude, and the prompt enters the session only on Enter', async () => {
    const { chat, claude } = await chatWithClaude();
    expect(await fill(chat, 'p-1', '看 @src/auth.rs ')).toEqual([filled('p-1')]);
    expect(boxOf(claude)).toEqual(['> 看 @src/auth.rs']);
    expect(await chat.take(10_000)).toEqual([]);

    claude.write('\r');
    const prompt = '看 @src/auth.rs';
    expect(await chat.take(1000)).toEqual([
      event({ kind: 'user', text: prompt, origin: 'composer', images: 0 }),
      ...working(1, prompt),
      permissionRequest(1),
    ]);
  });

  it('plays the turn the filled text’s words choose', async () => {
    const { chat, claude } = await chatWithClaude();
    await fill(chat, 'p-1', '慢慢看 @src/auth.rs ');
    claude.write('\r');
    const said = (await chat.take(1000)) as { event?: { kind?: string; text?: string } }[];
    expect(said.find((message) => message.event?.kind === 'thinking')?.event?.text).toBe(
      '這件事要花一點時間，我一步一步來。',
    );
  });

  it('puts a message’s text after its photos, between two spaces', async () => {
    const { chat, claude } = await chatWithClaude();
    claude.write(paste('/home/claude1/.cache/cm/s-1-images/a.png'));
    expect(await fill(chat, 'p-1', ' 這張圖 @src/auth.rs ', 'append')).toEqual([filled('p-1')]);
    expect(boxOf(claude)).toEqual(['> [Image #1]  這張圖 @src/auth.rs']);
    claude.write('\r');
    expect((await chat.take(100))[0]).toEqual(
      event({
        kind: 'user',
        text: '[Image #1]  這張圖 @src/auth.rs',
        origin: 'composer',
        images: 1,
      }),
    );
  });

  it('keeps what the terminal’s box already holds: a replace is refused as a draft', async () => {
    const { chat, claude } = await chatWithClaude();
    claude.write(paste('half a thought'));
    expect(await fill(chat, 'p-1', '看 @src/auth.rs ')).toEqual([filled('p-1', 'draft')]);
    expect(boxOf(claude)).toEqual(['> half a thought']);
  });

  it('is refused while a dialog holds the terminal', async () => {
    const { chat, claude } = await chatWithClaude();
    claude.write(paste('/model'));
    claude.write('\r');
    expect(await fill(chat, 'p-1', '看 @src/auth.rs ')).toEqual([filled('p-1', 'dialog')]);
  });

  it('blocks the next fill with a mention once, as the developer page asks', async () => {
    const { chat, claude } = await chatWithClaude();
    connection.scenarios.blockNextFill();
    expect(await fill(chat, 'p-1', ' 這張圖 ', 'append')).toEqual([filled('p-1')]);
    claude.write('\x03');
    expect(await fill(chat, 'p-2', '看 @src/auth.rs ')).toEqual([filled('p-2', 'dialog')]);
    expect(await fill(chat, 'p-3', '看 @src/auth.rs ')).toEqual([filled('p-3')]);
  });

  it('has no box to write without a claude beside the bridge', async () => {
    const chat = await openChat(connection);
    expect(await fill(chat, 'p-1', '看 @src/auth.rs ')).toEqual([filled('p-1', 'no_composer')]);
    expect(await chat.take(10_000)).toEqual([]);
  });

  it('waits with an Enter that comes while the terminal still answers, then sends', async () => {
    const { chat, claude } = await chatWithClaude();
    claude.write(paste('look at the folder'));
    claude.write('\r');
    await chat.take(100);

    await fill(chat, 'p-1', '看 @src/auth.rs ');
    claude.write('\r');
    const prompts = async (milliseconds: number) =>
      ((await chat.take(milliseconds)) as { event?: { kind?: string } }[]).filter(
        (message) => message.event?.kind === 'user',
      );
    expect(await prompts(500)).toEqual([]);
    expect(await prompts(5000)).toEqual([
      event({ kind: 'user', text: '看 @src/auth.rs', origin: 'composer', images: 0 }),
    ]);
  });

  it('drops a fill whose fields are out of bounds', async () => {
    const chat = await openChat(connection, undefined, { claude: [] });
    await vi.advanceTimersByTimeAsync(500);
    await chat.take();
    for (const command of [
      { requestId: 'P-1', text: 'a', mode: 'replace' },
      { requestId: 'p-1', text: '', mode: 'replace' },
      { requestId: 'p-1', text: 'x'.repeat(400_001), mode: 'replace' },
      { requestId: 'p-1', text: 'a', mode: 'insert' },
      { requestId: 'p-1', text: 7, mode: 'append' },
    ]) {
      chat.send({ type: 'fill_prompt', ...command });
    }
    expect(await chat.take(1000)).toEqual([]);
  });
});

describe('a plain message entered in the box, as the view sends every message', () => {
  /** The bridge's messages with the session file's random ids taken out. */
  const withoutRefs = (messages: readonly unknown[]) =>
    messages.map((message) => {
      const value = (message as { event?: { kind?: string } }).event;
      return value?.kind === 'user_ref' ? event({ ...value, ref: 'ref' }) : message;
    });

  it.each(['登入失敗', '慢慢來', '看看工具', '需要權限', '先提出計畫', '問我一個問題'])(
    'plays the turn “%s” asks for, as the plugin’s submit played it',
    async (prompt) => {
      const submitted = await openChat(connection);
      submitted.send({ type: 'submit', text: prompt });
      const played = await submitted.take(13_000);
      submitted.close();
      expect(played).toContainEqual(event({ kind: 'turn_start', turn: 'mock-turn-1' }));

      const { chat, claude } = await chatWithClaude();
      expect(await fill(chat, 'p-1', `${prompt} `)).toEqual([filled('p-1')]);
      claude.write('\r');
      const typed = await chat.take(13_000);
      expect(typed[0]).toEqual(
        event({ kind: 'user', text: prompt, origin: 'composer', images: 0 }),
      );
      expect(withoutRefs(typed.slice(1))).toEqual(withoutRefs(played));
    },
  );

  it('is dropped once the developer page fails the next message: no row, no turn', async () => {
    const { chat, claude } = await chatWithClaude();
    connection.scenarios.failNextSubmit();
    await fill(chat, 'p-1', '登入失敗 ');
    claude.write('\r');
    expect(await chat.take(5000)).toEqual([]);

    await fill(chat, 'p-2', '排版 ');
    claude.write('\r');
    const next = await chat.take(1000);
    expect(next[0]).toEqual(event({ kind: 'user', text: '排版', origin: 'composer', images: 0 }));
    expect(next).toContainEqual(event({ kind: 'turn_start', turn: 'mock-turn-1' }));
  });
});
