// A conversation with an account's Antigravity on the mock daemon's engine: asked once whether it
// may work in the folder, no terminal, and a no on a card that ends the turn.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { StartChat } from '@/gen/proto';
import { toApiError } from '../../errors';
import { MOCK_AGY_MODELS } from '../agy/models';
import { ids } from '../fixtures';
import { createMockConnection, type MockConnection } from '../index';
import { APP, command, openTab, send, TabWatch } from './tabTestKit';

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
const open = (options: Partial<StartChat> = {}) =>
  openTab(connection, {
    instance: ids.personal,
    provider: 'antigravity',
    trustsFolder: true,
    ...options,
  });
const hostOf = async (id: string) =>
  (await connection.client.call('chatHost.list', {})).find((host) => host.id === id);

async function readyTab(options: Partial<StartChat> = {}) {
  const tab = await open(options);
  const watch = new TabWatch(connection, tab.chat);
  await pass(1000);
  const tell = (action: Parameters<typeof command>[2]) =>
    command(connection, watch.followed ?? tab.chat, action);
  const card = () => watch.items.findLast(({ body }) => body.kind === 'card');
  const answer = (decision: 'allow' | 'allowSession' | 'deny', note?: string) =>
    tell({
      kind: 'answer',
      card: card()?.id ?? '',
      answer: { kind: 'permission', decision, ...(note ? { note } : {}) },
    });
  return { ...tab, watch, tell, card, answer };
}

describe('a conversation with Antigravity', () => {
  it('waits for a yes to its folder, which holds for the account from then on', async () => {
    const refused = await open({ trustsFolder: false }).catch(toApiError);
    expect(refused).toMatchObject({
      code: 'provider_folder_not_trusted',
      params: { provider: 'Antigravity', folder: APP },
    });
    await open();
    expect(await open({ trustsFolder: false })).toHaveProperty('chat');
  });

  it('runs without a terminal, on the models its own agent has, and with no mode of its own', async () => {
    const { host, watch } = await readyTab();
    expect(await hostOf(host)).toMatchObject({
      provider: 'antigravity',
      terminal: null,
      bridge: { state: { kind: 'running' } },
    });
    expect(watch.controls).toMatchObject({
      modes: ['default', 'acceptEdits', 'plan', 'bypass'],
      model: MOCK_AGY_MODELS[0]?.id,
      models: MOCK_AGY_MODELS,
    });
  });

  it('has what a Google account is offered, not what a key is', async () => {
    connection.scenarios.agy.play(2, 'account');
    const { watch } = await readyTab();
    expect(watch.controls?.modes).toEqual(['default', 'acceptEdits', 'plan', 'auto', 'bypass']);
    expect(watch.controls?.models).toHaveLength(2);
    expect(watch.controls?.efforts).toEqual(['low', 'medium', 'high', 'xhigh']);
  });

  it('starts as it would by itself where what was picked before is gone', async () => {
    const { watch } = await readyTab({ mode: 'auto', model: 'gone' });
    expect(watch.controls).toMatchObject({ mode: 'default', model: MOCK_AGY_MODELS[0]?.id });
    expect(watch.controls).not.toHaveProperty('pickedModel');
  });

  it('ends its turn on a no, and takes the reason for the next message', async () => {
    const { watch, tell, answer } = await readyTab();
    await tell(send('權限'));
    await pass(2000);
    await answer('deny', '先不要跑測試');
    await pass(10_000);
    const shown = watch.shown();
    const at = shown.indexOf('notice:turn_stopped_by_denial:');
    expect(shown.slice(at, at + 3)).toEqual([
      'notice:turn_stopped_by_denial:',
      'turnEnd:stopped',
      'user:先不要跑測試',
    ]);
  });

  it('works on where the no was to a subagent', async () => {
    const { watch, tell, answer } = await readyTab();
    await tell(send('子代理'));
    await pass(2000);
    await answer('deny');
    await pass(10_000);
    expect(watch.shown().at(-1)).toBe('turnEnd:done');
  });

  it('keeps a list of what there is to do for as long as the turn runs', async () => {
    const { chat, watch, tell } = await readyTab();
    await tell(send('清單'));
    await pass(3000);
    const statuses = async () => {
      const { plan } = await connection.client.call('chat.desktop', {
        chat: watch.followed ?? chat,
      });
      return plan.map(({ status }) => status);
    };
    expect(await statuses()).toEqual(['completed', 'failed', 'skipped', 'inProgress']);
    await pass(60_000);
    expect(await statuses()).toEqual([]);
  });

  it('does not ask again for what holds for the rest of the conversation', async () => {
    const { watch, tell, answer } = await readyTab();
    await tell(send('權限'));
    await pass(2000);
    await answer('allowSession');
    await pass(10_000);
    await tell(send('權限'));
    await pass(10_000);
    expect(watch.items.filter(({ body }) => body.kind === 'card')).toHaveLength(1);
    expect(watch.shown().at(-1)).toBe('turnEnd:done');
  });

  it('stops all that goes on behind it at once, with a turn running or none', async () => {
    const tab = await readyTab();
    const chat = tab.watch.followed ?? tab.chat;
    const tasks = async () =>
      (await connection.client.call('chat.desktop', { chat })).tasks.map(
        ({ title, state, result }) => [title, state, result],
      );
    const left = async () => {
      await tab.tell(send('放到背景跑'));
      await pass(10_000);
      expect(tab.watch.shown().at(-1)).toBe('turnEnd:done');
      expect((await tasks()).slice(-2)).toEqual([
        ['npm run dev', 'running', ''],
        ['npm run test:watch', 'running', ''],
      ]);
    };
    const states = async () => (await tasks()).map(([, state]) => state);
    await left();
    await tab.tell({ kind: 'stop' });
    expect(await states()).toEqual(['stopped', 'stopped']);
    // Nothing ran that could have been stopped but these.
    expect(tab.watch.shown().at(-1)).toBe('turnEnd:done');

    await left();
    await tab.tell(send('建置'));
    await pass(1000);
    await tab.tell({ kind: 'stop' });
    expect(new Set(await states())).toEqual(new Set(['stopped']));
    expect(tab.watch.items.at(-2)?.body).toEqual({
      kind: 'notice',
      code: 'turn_stopped',
      params: {},
    });
  });

  it('waits for a place while as many as may run are needed, and goes on by itself', async () => {
    const [first, second, third] = [await readyTab(), await readyTab(), await readyTab()];
    const recovery = async () => (await hostOf(third.host))?.recovery ?? null;
    await first.tell(send('放到背景跑'));
    await second.tell(send('權限'));
    await pass(10_000);
    const { live } = await connection.client.call('chat.list', {
      instance: ids.personal,
      limit: 1,
    });
    expect(live.map(({ state }) => state).toSorted()).toEqual(['idle', 'idle', 'needsApproval']);
    const running = await connection.client.call('chat.runningTasks', { instance: ids.personal });
    expect(running.map(({ tasks }) => tasks.length)).toEqual([2]);

    await third.tell(send('你好'));
    expect(third.watch.queue).toHaveLength(1);
    expect(await recovery()).toMatchObject({ state: 'waitingForPlace' });
    await first.tell({ kind: 'stop' });
    await pass(0);
    expect(await recovery()).toBeNull();
    await pass(20_000);
    expect(third.watch.queue).toEqual([]);
    expect(third.watch.shown().at(-1)).toBe('turnEnd:done');
  });

  it('waits for one no longer once it has nothing to say', async () => {
    const [first, second, third] = [await readyTab(), await readyTab(), await readyTab()];
    await first.tell(send('權限'));
    await second.tell(send('權限'));
    await pass(2000);
    await third.tell(send('你好'));
    await third.tell({
      kind: 'unqueue',
      entry: third.watch.queue[0]?.id ?? '',
      isBackToBox: true,
    });
    await pass(0);
    expect((await hostOf(third.host))?.recovery ?? null).toBeNull();
  });

  it('makes a copy of it up to a message, or says why there is none', async () => {
    const { chat, watch, tell } = await readyTab();
    const said = async (words: string) => {
      await tell(send(words));
      await pass(10_000);
      const body = watch.items.findLast((item) => item.body.kind === 'user')?.body;
      return body?.kind === 'user' ? (body.ref ?? null) : null;
    };
    const copy = async (at: string | null) => {
      const id = (watch.followed ?? chat).session;
      const question = { type: 'copy_session', id, at, mode: at ? 'before' : 'all' } as const;
      const asked = connection.client
        .call('chat.ask', { chat: watch.followed ?? chat, question })
        .catch(toApiError);
      await pass(1000);
      return asked;
    };
    const first = await said('你好');
    const second = await said('再說一次');
    expect(await copy(second)).toMatchObject({
      replies: [{ type: 'session_copied', id: expect.any(String), prompt: '再說一次', images: 0 }],
    });
    expect(await copy(first)).toMatchObject({ replies: [{ id: null, prompt: '你好' }] });
    await said('外面開著');
    expect(await copy(null)).toMatchObject({
      code: 'conversation_in_use',
      params: { place: 'terminal' },
    });
    await said('倒回過');
    expect(await copy(second)).toMatchObject({
      code: 'conflict',
      params: { reason: 'conversationChanged' },
    });
  });

  it('says why a turn failed', async () => {
    const { watch, tell } = await readyTab();
    await tell(send('停用'));
    await pass(5000);
    expect(watch.items.findLast(({ body }) => body.kind === 'notice')?.body).toMatchObject({
      code: 'turn_error',
      params: { kind: 'suspended', detail: expect.stringContaining('submit an appeal') },
    });
  });

  it.each([
    ['密鑰', { problem: { kind: 'keyRefused' } }],
    ['停用', { problem: { kind: 'suspended' } }],
    ['登出', { signIn: { kind: 'ended' } }],
  ])('leaves the account stuck on the same: %s', async (words, status) => {
    const { tell } = await readyTab();
    await tell(send(words));
    await pass(5000);
    const views = await connection.client.call('instance.list', null);
    const providers = views.find(({ instance }) => instance.slot === 2)?.status.providers;
    expect(providers?.[0]).toMatchObject(status);
  });

  it.each([
    ['signedOut', 'provider_signed_out'],
    ['keyRefused', 'provider_key_refused'],
    ['suspended', 'provider_suspended'],
    ['settingsBroken', 'provider_settings_broken'],
  ] as const)('does not open while its account is %s', async (which, code) => {
    connection.scenarios.agy.play(2, which);
    const { host } = await open();
    await pass(1000);
    expect((await hostOf(host))?.bridge?.state).toMatchObject({ kind: 'failed', error: { code } });
  });
});
