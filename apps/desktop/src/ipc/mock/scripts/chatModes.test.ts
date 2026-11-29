import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '../index';
import { event, openChat, parsed, type startClaude } from './chatHarness';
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

type Chat = Awaited<ReturnType<typeof openChat>>;
type Claude = ReturnType<typeof startClaude>;

const STYLES = ['default', 'Proactive', 'Concise', 'Explanatory', 'Learning'];

/** What the plugin says of the session's modes: the defaults, changed by `change`. */
const modes = (change: object = {}) =>
  event({
    kind: 'modes',
    fast: false,
    outputStyle: null,
    outputStyles: [...STYLES, 'Diagrams first'],
    isStyleListComplete: true,
    isStyleLocked: false,
    ...change,
  });

/** What the bridge said within `milliseconds`, each line checked against the app's own parser. */
async function said(chat: Chat, milliseconds = 0): Promise<unknown[]> {
  const messages = await chat.take(milliseconds);
  for (const message of messages) expect(parsed(message)).toEqual(message);
  return messages;
}

async function setFast(chat: Chat, requestId: string, isOn: boolean) {
  chat.send({ type: 'set_fast', requestId, isOn });
  expect(await chat.take(299)).toEqual([]);
  return said(chat, 1);
}

async function setStyle(chat: Chat, requestId: string, name: string) {
  chat.send({ type: 'set_output_style', requestId, name });
  return said(chat, 300);
}

const paste = (text: string) => `\x1b[200~${text}\x1b[201~`;
const shown = (claude: Claude) => renderScreen(claude.screen()).join('\n');

describe('the mock plugin’s fast mode and output styles', () => {
  it('reads the modes: fast off, the default style, the five built in and one of the person’s', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'read_modes' });
    expect(await said(chat)).toEqual([modes()]);
  });

  it('turns fast mode on and off in the CLI’s words, and the setting lasts for the account', async () => {
    const chat = await openChat(connection);
    expect(await setFast(chat, 'm-1', true)).toEqual([
      event({ kind: 'fast', requestId: 'm-1', isOn: true, text: 'Fast mode ON', setting: true }),
    ]);
    const other = await openChat(connection);
    other.send({ type: 'read_modes' });
    expect(await said(other)).toEqual([modes({ fast: true })]);

    expect(await setFast(chat, 'm-2', false)).toEqual([
      event({ kind: 'fast', requestId: 'm-2', isOn: false, text: 'Fast mode OFF', setting: false }),
    ]);
  });

  it('is refused for want of usage credits, or answered in silence, as the developer page asks', async () => {
    const chat = await openChat(connection);
    connection.scenarios.fastMode('refused');
    expect(await setFast(chat, 'm-1', true)).toEqual([
      event({
        kind: 'fast',
        requestId: 'm-1',
        isOn: true,
        text: 'Fast mode requires usage credits',
        setting: false,
      }),
    ]);
    connection.scenarios.fastMode('silent');
    expect(await setFast(chat, 'm-2', true)).toEqual([
      event({ kind: 'fast', requestId: 'm-2', isOn: true, text: '', setting: true }),
    ]);
    connection.scenarios.fastMode('ok');
    expect(connection.scenarios.chatSwitches().fastMode).toBe('ok');
  });

  it('changes the output style for the folder: the modes first, then the answer', async () => {
    const chat = await openChat(connection);
    expect(await setStyle(chat, 'm-1', 'concise')).toEqual([
      modes({ outputStyle: 'Concise' }),
      event({
        kind: 'output_style',
        requestId: 'm-1',
        name: 'concise',
        current: 'Concise',
        text: 'Set output style to Concise',
      }),
    ]);
    const other = await openChat(connection);
    other.send({ type: 'read_modes' });
    expect(await said(other)).toEqual([modes({ outputStyle: 'Concise' })]);

    expect(await setStyle(chat, 'm-2', 'Default')).toMatchObject([
      modes(),
      { event: { kind: 'output_style', current: null } },
    ]);
    expect(await setStyle(chat, 'm-3', 'Nope')).toMatchObject([
      modes(),
      { event: { current: null, text: 'Unknown output style: Nope' } },
    ]);
  });

  it('tells an open tab at once when the styles are locked or the list is incomplete', async () => {
    const chat = await openChat(connection);
    connection.scenarios.outputStyles('locked');
    expect(await said(chat)).toEqual([]);
    chat.send({ type: 'read_modes' });
    expect(await said(chat)).toEqual([modes({ isStyleLocked: true })]);
    expect(await setStyle(chat, 'm-1', 'Concise')).toMatchObject([
      modes({ isStyleLocked: true }),
      { event: { current: null, text: 'Output style is managed by your organization.' } },
    ]);

    connection.scenarios.outputStyles('partial');
    expect(await said(chat)).toEqual([modes({ outputStyles: STYLES, isStyleListComplete: false })]);
    connection.scenarios.outputStyles('ok');
    expect(await said(chat)).toEqual([modes()]);
  });

  it('reports /fast and /output-style typed in the terminal, which prints the CLI’s words', async () => {
    const chat = await openChat(connection, undefined, { claude: [] });
    const claude = chat.claude as Claude;
    await vi.advanceTimersByTimeAsync(500);
    await chat.take();

    claude.write(paste('/fast'));
    claude.write('\r');
    expect(await said(chat)).toEqual([
      event({ kind: 'fast', requestId: null, isOn: null, text: 'Fast mode ON', setting: true }),
    ]);
    await chat.take(1000);
    expect(shown(claude)).toContain('⎿  Fast mode ON');

    claude.write(paste('/fast off'));
    claude.write('\r');
    expect(await said(chat)).toEqual([
      event({ kind: 'fast', requestId: null, isOn: false, text: 'Fast mode OFF', setting: false }),
    ]);
    await chat.take(1000);

    claude.write(paste('/output-style Learning'));
    claude.write('\r');
    expect(await said(chat)).toEqual([modes({ outputStyle: 'Learning' })]);
  });

  it('drops a switch whose fields are out of bounds', async () => {
    const chat = await openChat(connection);
    for (const command of [
      { type: 'set_fast', requestId: 'm-1', isOn: 'yes' },
      { type: 'set_fast', requestId: 'M-1', isOn: true },
      { type: 'set_output_style', requestId: 'm-1', name: '' },
      { type: 'set_output_style', requestId: 'm-1', name: 'x'.repeat(101) },
      { type: 'set_output_style', requestId: 'm-1', name: 'Concise\n' },
    ]) {
      chat.send(command);
    }
    expect(await chat.take(1000)).toEqual([]);
  });
});
