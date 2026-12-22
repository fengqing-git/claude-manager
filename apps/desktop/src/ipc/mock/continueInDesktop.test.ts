import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { toApiError } from '../errors';
import type { StreamEvent } from '../types';
import { command, openTab, send, TabWatch } from './chats/tabTestKit';
import { ids } from './fixtures';
import { createMockConnection, type MockConnection } from './index';
import { mockSessionId } from './scripts/chatHistory';

let connection: MockConnection;

beforeEach(async () => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
  await vi.advanceTimersByTimeAsync(0);
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

const pass = (milliseconds: number) => vi.advanceTimersByTimeAsync(milliseconds);

/** Installed first where the account has none yet. */
async function openDesktop(instance: string) {
  const opened = connection.desktopApp.open(instance);
  await pass(1000);
  await opened;
}

/** What came of it: Claude Desktop's answer, or the refusal's code and params. */
async function go(session: string, { instance = ids.work as string, stop = false } = {}) {
  const answer = connection.client
    .call('conversations.continueInDesktop', { instance, session, stop })
    .then(
      (result) => result.answer,
      (error: unknown) => {
        const { code, params } = toApiError(error);
        return { code, params };
      },
    );
  await pass(10);
  return answer;
}

const placesOf = (session: string) => connection.client.call('conversations.inUse', { session });

describe('the mock’s Claude Desktop taking a conversation up', () => {
  it('needs to be open first, and has it open from then on until it quits', async () => {
    const session = mockSessionId(1);
    expect(await go(session)).toEqual({ code: 'not_found', params: { app: 'claude' } });
    await openDesktop(ids.work);
    expect(await go(session)).toBe('opened');
    expect(await placesOf(session)).toEqual([{ instance: ids.work, busy: false, desktop: true }]);
    // Handed over again, it is still there.
    expect(await go(session)).toBe('opened');
    await connection.desktopApp.close(ids.work);
    expect(await placesOf(session)).toEqual([]);
  });

  it('leaves one alone that is at work elsewhere', async () => {
    await openDesktop(ids.work);
    await openDesktop(ids.personal);
    expect(await go(mockSessionId(3))).toMatchObject({ params: { place: 'thisComputer' } });
    expect(await go(mockSessionId(2))).toMatchObject({
      code: 'conversation_in_use',
      params: { place: 'account', name: 'Personal' },
    });
    // In its own account it can be stopped, if the person says so.
    const own = { instance: ids.personal };
    expect(await go(mockSessionId(2), own)).toMatchObject({ params: { place: 'linux' } });
    expect(await go(mockSessionId(2), { ...own, stop: true })).toBe('opened');
    // From then on it only leads back there.
    expect(await go(mockSessionId(2), own)).toBe('opened');
  });

  it('keeps what it has open from starting here, unless the person takes it over', async () => {
    const session = mockSessionId(1);
    await openDesktop(ids.work);
    expect(await go(session)).toBe('opened');
    const start = (resume: { isFork: boolean; takeOver?: boolean }) =>
      openTab(connection, { resume: { session, ...resume } });
    const refusal = await start({ isFork: false }).catch(toApiError);
    expect(refusal).toMatchObject({
      code: 'conversation_in_use',
      params: { place: 'openInDesktop', instance: ids.work },
    });
    await expect(start({ isFork: true })).resolves.toBeDefined();
    await expect(start({ isFork: false, takeOver: true })).resolves.toMatchObject({
      chat: { session },
    });
  });

  it('ends the tab’s conversation first, once its turn is done or cut off', async () => {
    await openDesktop(ids.work);
    const { chat, host } = await openTab(connection);
    const watch = new TabWatch(connection, chat);
    const heard: StreamEvent[] = [];
    connection.client.attachChatHost(
      { host, role: 'terminal' },
      { onData: () => {}, onEvent: (event) => heard.push(event) },
    );
    await pass(1000);
    await command(connection, chat, send('hello'));
    expect(await go(chat.session)).toEqual({
      code: 'conversation_in_use',
      params: { place: 'linux' },
    });
    expect(watch.ended).toBeNull();

    expect(await go(chat.session, { stop: true })).toBe('opened');
    expect(watch.ended).toBe('exited');
    // So its tab ends too, rather than show a terminal in its place.
    expect(heard.at(-1)).toEqual({ exit: { signal: 'HUP' } });
    const hosts = await connection.client.call('chatHost.list', {});
    expect(hosts.find((one) => one.id === host)?.state).toEqual({
      kind: 'ended',
      endedBy: 'claude_desktop',
    });
  });
});
