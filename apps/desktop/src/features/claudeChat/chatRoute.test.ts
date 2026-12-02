import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { chatCalls } from '@/ipc/chat';
import { answerAppRequest, ask, send } from './chatRoute';
import { refreshSessions } from './history/historyActions';
import { useHistoryStore } from './history/historyStore';
import { dropDaemonPort } from './viewer/daemonAsk';
import { dropLink, putLink } from './viewer/daemonLink';
import { FakeChatClient } from './viewer/daemonTestKit';
import { chatRef } from './viewer/fixtures/daemonLog';

const DAEMON_TAB = 'tab-daemon';
let fake: FakeChatClient;

const questions = () =>
  fake.sent('chat.ask').map((params) => (params as { question: Record<string, unknown> }).question);

beforeEach(() => {
  fake = new FakeChatClient();
  putLink({
    tabId: DAEMON_TAB,
    calls: chatCalls(fake as never),
    client: fake as never,
    instance: chatRef().instance,
    host: 'h1',
    capabilities: [],
    chat: chatRef(),
  });
});

afterEach(() => {
  dropDaemonPort(DAEMON_TAB);
  dropLink(DAEMON_TAB);
});

describe('a tab’s questions to its bridge', () => {
  it('asks its repository through `chat.ask`, and gets the bridge’s answer back', async () => {
    fake.answer('chat.ask', () => ({
      replies: [{ type: 'worktree_status', requestId: 'theirs', path: '/work', worktree: null }],
    }));
    const answer = await ask(DAEMON_TAB, { type: 'worktree_status', path: '/work', detail: false });
    expect(questions()).toEqual([{ type: 'worktree_status', path: '/work', detail: false }]);
    expect(answer).toMatchObject({ type: 'worktree_status', path: '/work', worktree: null });
  });

  it('answers a question the view asks, as the bridge would', async () => {
    fake.answer('chat.ask', () => ({
      replies: [{ type: 'files', entries: [], isPartial: false }],
    }));
    const answer = await ask(DAEMON_TAB, { type: 'list_files', query: 'src', limit: 24 }, 5000);
    expect(questions()).toEqual([{ type: 'list_files', query: 'src', limit: 24 }]);
    expect(answer?.type).toBe('files');
  });

  it('hands what the bridge answers a sent question to whoever waits for it', async () => {
    fake.answer('chat.ask', () => ({ replies: [{ type: 'history_list', sessions: [] }] }));
    refreshSessions(DAEMON_TAB);
    expect(questions()).toEqual([{ type: 'list_sessions' }]);
    await vi.waitFor(() =>
      expect(useHistoryStore.getState().tabs[DAEMON_TAB]?.listState).not.toBe('loading'),
    );
  });

  it('says a question failed when it could not be asked', async () => {
    fake.answer('chat.ask', () => {
      throw { code: 'busy', message: 'four at once' };
    });
    const answer = await ask(DAEMON_TAB, { type: 'repo_info' });
    expect(answer).toBeNull();
  });

  it('answers what Claude asks the app with `answerAppRequest`, and stops with `stop`', async () => {
    fake
      .answer('chat.desktopCommand', () => null)
      .answer('chat.command', () => ({ outcome: 'done' }));
    answerAppRequest(DAEMON_TAB, 'r1', 'allow', { outcome: 'started', id: 's2' });
    send(DAEMON_TAB, { type: 'abort' });
    await vi.waitFor(() => expect(fake.calls).toHaveLength(2));
    expect(fake.sent('chat.desktopCommand')[0]).toMatchObject({
      chat: chatRef(),
      action: {
        kind: 'answerAppRequest',
        request: 'r1',
        decision: 'allow',
        answers: { outcome: 'started', id: 's2' },
      },
    });
    expect(fake.sent('chat.command')[0]).toMatchObject({ action: { kind: 'stop' } });
  });
});
