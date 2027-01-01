import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { describeError } from '@/i18n/errorText';
import type { ApiError, StreamEvent } from '../types';
import { APP, command, openTab, send, TabWatch } from './chats/tabTestKit';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';

let connection: MockConnection;

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await vi.advanceTimersByTimeAsync(0);
  connection.scenarios.agy.play(2, 'apiKey');
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);

/** A conversation with Antigravity, and what to look at and ask of it. */
async function openChat() {
  const { host, chat } = await openTab(connection, {
    instance: ids.personal,
    provider: 'antigravity',
    trustsFolder: true,
  });
  const watch = new TabWatch(connection, chat);
  await pass(1000);
  const now = () => watch.followed ?? chat;
  const state = async () =>
    (await connection.client.call('chatHost.list', {})).find((one) => one.id === host)?.state;
  return { now, state };
}

function openTerminal(session: string, stopsWork?: true) {
  const heard: StreamEvent[] = [];
  let screen = '';
  const terminal = connection.client.attachTerminal(
    {
      instance: ids.personal,
      program: { shell: { argv: ['agy', '--conversation', session] } },
      cwd: APP,
      tty: { cols: 80, rows: 24, term: 'xterm-256color' },
      env: { colorterm: null, termProgram: null, termProgramVersion: null },
      origin: 'test',
      clipboard: false,
      ...(stopsWork ? { stopsWork } : {}),
    },
    {
      onEvent: (event) => heard.push(event),
      onData: (data) => {
        screen += new TextDecoder().decode(data);
      },
    },
  );
  const refusal = (): ApiError | undefined =>
    heard.flatMap((event) => ('error' in event ? [event.error] : []))[0];
  return { ...terminal, refusal, screen: () => screen };
}

describe('the mock’s one place at a time for a conversation with Antigravity', () => {
  it('ends the chat for the terminal, and says when it is back', async () => {
    const { now, state } = await openChat();
    const terminal = openTerminal(now().session);
    await pass(1000);
    expect(terminal.refusal()).toBeUndefined();
    expect(terminal.screen()).toContain('Antigravity CLI');
    expect(terminal.screen()).toContain(now().session);
    expect(await state()).toEqual({ kind: 'ended', endedBy: 'terminal' });

    const second = openTerminal(now().session);
    await pass(1000);
    expect(second.refusal()?.params).toMatchObject({ place: 'terminal', provider: 'Antigravity' });

    terminal.write('\x03\x03');
    await pass(10);
    expect(await state()).toEqual({ kind: 'ended', endedBy: 'exited' });
  });

  it('ends an answer only for somebody who agreed', async () => {
    const { now, state } = await openChat();
    await command(connection, now(), send('很慢'));
    await pass(100);
    const asked = openTerminal(now().session);
    await pass(1000);
    expect(asked.refusal()?.params).toMatchObject({ place: 'linux', atWork: 'true' });
    expect(await state(), 'it still answers').toEqual({ kind: 'live' });

    const agreed = openTerminal(now().session, true);
    await pass(1000);
    expect(agreed.refusal()).toBeUndefined();
    expect(await state()).toEqual({ kind: 'ended', endedBy: 'terminal' });
    agreed.close();
    expect(await state()).toEqual({ kind: 'ended', endedBy: 'exited' });
  });

  it('is refused in words that say where it is', async () => {
    const { now } = await openChat();
    const terminal = openTerminal(now().session);
    await pass(1000);
    const second = openTerminal(now().session);
    await pass(1000);
    const refusal = second.refusal();
    expect(refusal && describeError(refusal, 'zh-TW').title).toContain('終端機');
    terminal.close();
  });
});
