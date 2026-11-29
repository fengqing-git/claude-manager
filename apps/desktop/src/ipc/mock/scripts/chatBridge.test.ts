import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '../index';
import { acknowledged, asking, planApproved, planKept, stopped } from './cardHarness';
import {
  answered,
  concluding,
  event,
  inFolder,
  openChat,
  permissionRequest,
  working,
} from './chatHarness';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

describe('the mock’s chat bridge', () => {
  it('installs the plugin, which then says hello from an account without an organization', async () => {
    const { started } = await openChat(connection);
    expect(started).toEqual([
      {
        type: 'ready',
        pluginDir: '/mock/plugin',
        rendezvous: '/mock/rendezvous-1.json',
        cli: '2.1.325',
        marketplace: 'installed',
      },
      {
        type: 'hello',
        protocol: 2,
        cli: '2.1.325',
        model: 'claude-opus-5-5',
        effort: 'xhigh',
        session: expect.any(String),
        plugin: '0.1.6',
        tier: 'user',
        managed: false,
        baseRef: 'fresh',
      },
      inFolder(),
    ]);
  });

  it('names a rendezvous of its own for each tab', async () => {
    const first = await openChat(connection);
    const second = await openChat(connection);
    expect([first.rendezvous, second.rendezvous]).toEqual([
      '/mock/rendezvous-1.json',
      '/mock/rendezvous-2.json',
    ]);
  });

  it('works up to a command, asks the view for permission, and runs it once allowed', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '登入失敗' });
    expect(await chat.take(1000)).toEqual([...working(1, '登入失敗'), permissionRequest(1)]);
    expect(await chat.take(60_000)).toEqual([]);

    chat.send({ type: 'answer', id: '1', decision: 'allow' });
    expect(await chat.take(1000)).toEqual([answered('1', 'allow'), ...concluding(1)]);
  });

  it('runs the command when it is allowed for the rest of the session', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '登入失敗' });
    await chat.take(1000);

    chat.send({ type: 'answer', id: '1', decision: 'allow_session' });
    expect(await chat.take(1000)).toEqual([answered('1', 'allow_session'), ...concluding(1)]);
  });

  it('ends the command as an error when the person says no, with their reason if they gave one', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '登入失敗' });
    await chat.take(1000);
    chat.send({ type: 'answer', id: '1', decision: 'deny', message: '先不要跑' });
    expect(await chat.take(1000)).toEqual([answered('1', 'deny'), ...concluding(1, '先不要跑')]);

    chat.send({ type: 'submit', text: '再試一次' });
    expect(await chat.take(1000)).toEqual([...working(2, '再試一次'), permissionRequest(2)]);
    chat.send({ type: 'answer', id: '2', decision: 'deny' });
    expect(await chat.take(1000)).toEqual([
      answered('2', 'deny'),
      ...concluding(2, 'Declined in the chat view.'),
    ]);
  });

  it('hands a waiting permission to the terminal when that is shown, and ends with a stop', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '登入失敗' });
    await chat.take(1000);

    chat.send({ type: 'view', view: 'terminal' });
    expect(await chat.take(60_000)).toEqual([{ type: 'permission_cancel', id: '1' }]);
    chat.send({ type: 'view', view: 'chat' });
    expect(await chat.take(60_000)).toEqual([]);

    chat.send({ type: 'abort' });
    expect(await chat.take(1000)).toEqual(stopped(1));
  });

  it('asks a question on a card that stays with the view until it is answered', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '問我一個問題' });
    expect(await chat.take(1000)).toEqual(asking('question', 1, '問我一個問題'));

    chat.send({ type: 'view', view: 'terminal' });
    expect(await chat.take(60_000)).toEqual([]);

    chat.send({
      type: 'answer',
      id: '1',
      decision: 'allow',
      answers: { '要先修哪個部分？': '登入' },
    });
    expect(await chat.take(1000)).toEqual([answered('1', 'allow'), ...acknowledged(1)]);
  });

  it('moves a question nobody answered in time to the terminal, and refuses a late answer', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '問我一個問題，看卡片逾時' });
    expect(await chat.take(1000)).toEqual(asking('question', 1, '問我一個問題，看卡片逾時'));

    expect(await chat.take(5000)).toEqual([
      { type: 'permission_cancel', id: '1', reason: 'expired' },
    ]);
    expect(await chat.take(2000)).toEqual([
      event({ kind: 'attention', reason: 'question', message: '要先修哪個部分？', skipped: false }),
    ]);
    chat.send({
      type: 'answer',
      id: '1',
      decision: 'allow',
      answers: { '要先修哪個部分？': '登入' },
    });
    expect(await chat.take(1000)).toEqual([{ type: 'answer_refused', id: '1', reason: 'expired' }]);

    // Only the terminal answers it now.
    chat.send({ type: 'view', view: 'terminal' });
    expect(await chat.take(60_000)).toEqual(acknowledged(1));
  });

  it('ends a turn whose question waits when the person stops it, and takes the card away', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '問我一個問題' });
    await chat.take(1000);

    chat.send({ type: 'abort' });
    expect(await chat.take()).toEqual(stopped(1, '1'));
    chat.send({ type: 'answer', id: '1', decision: 'allow', answers: {} });
    expect(await chat.take(60_000)).toEqual([]);
  });

  it('proposes a plan on a card: its call ends approved, or as an error when planning goes on', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '先提出計畫' });
    expect(await chat.take(1000)).toEqual(asking('plan', 1, '先提出計畫'));
    chat.send({ type: 'answer', id: '1', decision: 'allow' });
    expect(await chat.take(1000)).toEqual([answered('1', 'allow'), ...planApproved(1)]);

    chat.send({ type: 'submit', text: '再提一次計畫' });
    expect(await chat.take(1000)).toEqual(asking('plan', 2, '再提一次計畫'));
    chat.send({ type: 'answer', id: '2', decision: 'deny' });
    expect(await chat.take(1000)).toEqual([answered('2', 'deny'), ...planKept(2)]);
  });

  it('takes the words that script an organization’s objection as any other prompt', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '拒絕' });
    expect(await chat.take(1000)).toEqual([...working(1, '拒絕'), permissionRequest(1)]);
    chat.send({ type: 'answer', id: '1', decision: 'allow' });
    expect(await chat.take(1000)).toEqual([answered('1', 'allow'), ...concluding(1)]);

    chat.send({ type: 'submit', text: '確認這個問題' });
    expect(await chat.take(1000)).toEqual(asking('question', 2, '確認這個問題'));
    chat.send({ type: 'answer', id: '2', decision: 'allow' });
    expect(await chat.take(60_000)).toEqual([answered('2', 'allow'), ...acknowledged(2)]);
  });

  it('stops the default turn before its command: the steps it had left never come', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '登入失敗' });
    expect(await chat.take(300)).toEqual(working(1, '登入失敗').slice(0, 13));

    chat.send({ type: 'abort' });
    expect(await chat.take()).toEqual(stopped(1));
    expect(await chat.take(60_000)).toEqual([]);
  });

  it('takes the waiting permission card away with the turn it belongs to', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '登入失敗' });
    await chat.take(1000);

    chat.send({ type: 'abort' });
    expect(await chat.take()).toEqual(stopped(1, '1'));
    chat.send({ type: 'answer', id: '1', decision: 'allow' });
    expect(await chat.take(60_000)).toEqual([]);

    chat.send({ type: 'abort' });
    expect(await chat.take(1000)).toEqual([]);
  });

  it('keeps the background work of a finished turn going when a later turn is stopped', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '放到背景' });
    await chat.take(100);
    chat.send({ type: 'submit', text: 'slow' });
    await chat.take(100);

    chat.send({ type: 'abort' });
    expect(await chat.take()).toEqual(stopped(2));
    const later = (await chat.take(10_000)) as { event?: { kind?: string } }[];
    expect(later.map((message) => message.event?.kind)).toContain('task_end');
    expect(later.map((message) => message.event?.kind)).not.toContain('turn_end');
  });

  it('stops a turn that enters a worktree before the call ends: the session stays put', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'submit', text: '進入 worktree' });
    await chat.take(300);

    chat.send({ type: 'abort' });
    expect(await chat.take(60_000)).toEqual(stopped(1));
  });

  it('switches the model with /model and the effort with /effort, and runs at both', async () => {
    const chat = await openChat(connection);
    chat.send({ type: 'switch_model', requestId: 'm-1', model: 'sonnet' });
    expect(await chat.take(1000)).toEqual([
      event({ kind: 'model', requestId: null, model: 'claude-sonnet-5-5', text: '' }),
      event({
        kind: 'model',
        requestId: 'm-1',
        model: 'claude-sonnet-5-5',
        text: 'Set model to `sonnet` and saved as your default for new sessions',
      }),
    ]);
    chat.send({ type: 'switch_effort', requestId: 'm-3', level: 'high' });
    expect(await chat.take(1000)).toEqual([
      event({ kind: 'effort', requestId: null, level: 'high', text: '' }),
      event({
        kind: 'effort',
        requestId: 'm-3',
        level: 'high',
        text: 'Set effort level to high (saved as your default for new sessions)',
      }),
    ]);
    chat.send({ type: 'switch_effort', requestId: 'm-4', level: 'extreme' });
    expect(await chat.take(1000)).toEqual([
      event({
        kind: 'effort',
        requestId: 'm-4',
        level: null,
        text: 'Unknown option: extreme. Options: low, medium, high, xhigh, max, auto',
      }),
    ]);
    chat.send({ type: 'submit', text: '錯誤' });
    expect((await chat.take(1000))[1]).toEqual(
      event({ kind: 'step', model: 'claude-sonnet-5-5', effort: 'high' }),
    );

    chat.send({ type: 'switch_model', requestId: 'm-2', model: 'nonexistent' });
    expect(await chat.take(1000)).toEqual([
      event({
        kind: 'model',
        requestId: 'm-2',
        model: 'claude-sonnet-5-5',
        text: 'API error: 404 model nonexistent not found · model not changed',
      }),
    ]);
  });
});
