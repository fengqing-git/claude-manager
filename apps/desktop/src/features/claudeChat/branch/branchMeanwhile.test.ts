// What a tab still holds as its conversation is gone back in, and what becomes of it while the copy
// is made: messages that wait, words in the box, a turn that starts, the tab itself.
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { closeTabByPerson } from '@/features/terminal/tabActions';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { Provider, QueuedMessage } from '@/gen/proto';
import { i18n } from '@/i18n';
import { toastQueue } from '@/ui/Toast';
import { useChatStore } from '../chatStore';
import { asDraft, readDraft, setDraftText } from '../draft/draftStore';
import { useKeptDrafts } from '../draft/keptDrafts';
import { finishRewind } from '../rewind/rewindActions';
import { REPORT_HEAD } from '../subSession/subSessionModel';
import { type AgentTab, closeAgentTabs, openAgentTab } from '../viewer/agentTabKit';
import { discard, takeBack } from '../viewer/daemonQueue';
import { sendDraft } from '../viewer/daemonSend';
import { MAX_QUEUE_PREVIEW_CHARS } from '../viewer/limits';
import { branch } from './branchActions';
import { peekHandover } from './handover';
import { tellNotBranched } from './notBranched';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
  disposeTerminal: (id: string) => import('../chatTabs').then(({ forgetChat }) => forgetChat(id)),
}));

const PROVIDERS = ['claude', 'codex', 'antigravity'] as const;
const COPY = 'cccccccc-2222-4333-8444-555555555555';
const REF = 'step-7';
const PHOTO = { id: 'photo', mediaType: 'image/png' as const, bytes: 3 };

const waits = (id: string, text: string, parts: Partial<QueuedMessage> = {}): QueuedMessage => ({
  id,
  key: `send-${id}`,
  text,
  images: [],
  isFailed: false,
  ...parts,
});
const WAITING = waits('q1', 'and the tests');
const WITH_PHOTO = waits('q2', 'like this', { images: [PHOTO] });

let tab: AgentTab;

async function open(provider: Provider, queue: QueuedMessage[] = [], images = 0) {
  tab = await openAgentTab(provider, {}, (log) => {
    log.add('user-1', {
      kind: 'user',
      text: 'fix the login',
      images: images > 0 ? [PHOTO] : [],
      fromQueue: false,
      ref: REF,
    });
    log.queue = queue;
  });
  const copied = { type: 'session_copied', id: COPY, prompt: 'fix the login', images };
  tab.fake.answer('chat.ask', () => ({ replies: [copied] }));
}

/** Holds back what the daemon answers to `method` until it is let go. */
function hold(method: 'chat.ask' | 'chat.image' | 'chat.command', answer: unknown) {
  let letGo = () => {};
  const held = new Promise<void>((resolve) => {
    letGo = resolve;
  });
  tab.fake.answer(method, async () => {
    await held;
    return answer;
  });
  return letGo;
}
const holdCopy = () =>
  hold('chat.ask', {
    replies: [{ type: 'session_copied', id: COPY, prompt: 'fix the login', images: 0 }],
  });

const go = (kind: 'rewind' | 'fork' = 'rewind') =>
  branch(tab.id, { at: REF, mode: 'before' }, kind, 'prompt', () => asDraft(readDraft(tab.id)));
const copies = () =>
  tab.fake.sent('chat.ask').filter((ask) => JSON.stringify(ask).includes('copy_session'));
const asked = () => vi.waitFor(() => expect(copies()).toHaveLength(1));

const tabs = () => useTerminalStore.getState().tabs;
const others = () => Object.keys(tabs()).filter((id) => id !== tab.id);
const boxes = () => others().map((id) => peekHandover(id)?.text);
const toasts = () => toastQueue.visibleToasts.map(({ content }) => content.title);

/** Nothing was gone back in: the tab is there as it was, and the person hears why. */
function expectKept(result: Awaited<ReturnType<typeof go>>, title: string) {
  expect(tabs()[tab.id]).toBeDefined();
  expect(others()).toEqual([]);
  tellNotBranched(result, i18n.t);
  expect(toasts()).toEqual([title]);
}

beforeEach(() => toastQueue.clear());
afterEach(() => {
  closeAgentTabs();
  for (const id of Object.keys(tabs())) useTerminalStore.getState().closeTab(id);
  useKeptDrafts.setState({ texts: {} });
});

describe('a message that waits as the conversation is gone back in', () => {
  it.each(PROVIDERS)(
    'goes into the box of the next one, before what is written: %s',
    async (who) => {
      await open(who, [WAITING, waits('q3', 'then the docs')]);
      setDraftText(tab.id, 'half written');
      expect(await go()).toBe('done');
      expect(boxes()).toEqual(['fix the login\n\nand the tests\n\nthen the docs\n\nhalf written']);
    },
  );

  it.each(PROVIDERS)('keeps the tab where this window holds only part of it: %s', async (who) => {
    await open(who, [WAITING, WITH_PHOTO]);
    const result = await go();
    expect(result).toBe('waiting');
    expect(copies()).toEqual([]);
    expectKept(result, '有等待中的訊息帶不過去，所以沒有倒回');
    expect(tab.chat().waiting).toHaveLength(2);
  });

  it('keeps it for a long one too, which comes as its start alone', async () => {
    await open('antigravity', [waits('q4', 'x'.repeat(MAX_QUEUE_PREVIEW_CHARS))]);
    expect(await go()).toBe('waiting');
  });

  it('is not put there while it is being deleted', async () => {
    await open('claude', [WAITING]);
    const letGo = hold('chat.command', { outcome: 'done' });
    discard(tab.id, WAITING.id);
    expect(await go()).toBe('done');
    expect(boxes()).toEqual(['fix the login']);
    letGo();
  });

  it.each(PROVIDERS)('never becomes the person’s when a sub-session said it: %s', async (who) => {
    await open(who, [waits('q5', `${REPORT_HEAD} “Tests” is done: all green.`)]);
    expectKept(await go(), '有等待中的訊息帶不過去，所以沒有倒回');
    expect(copies()).toEqual([]);
  });

  it('stays where it is as the conversation is forked', async () => {
    await open('antigravity', [WAITING, WITH_PHOTO]);
    expect(await go('fork')).toBe('done');
    expect(boxes()).toEqual(['fix the login']);
    expect(tab.chat().waiting).toHaveLength(2);
  });

  it('offers the conversation half again once files were restored', async () => {
    await open('claude', [WITH_PHOTO]);
    const point = { promptId: 'user-1', ref: REF, text: 'fix the login' };
    useChatStore.getState().setPendingRewind(tab.id, point);
    expect(await finishRewind(tab.id, null)).toBe('waiting');
    expect(tab.chat().pendingRewind).toEqual(point);
  });
});

describe('while the copy is made', () => {
  it.each(PROVIDERS)('what is typed and sent goes along: %s', async (who) => {
    await open(who);
    const letGo = holdCopy();
    setDraftText(tab.id, 'half');
    const going = go();
    await asked();
    setDraftText(tab.id, 'half written');
    tab.says((log) => log.setQueue([WAITING]));
    letGo();
    expect(await going).toBe('done');
    expect(boxes()).toEqual(['fix the login\n\nand the tests\n\nhalf written']);
  });

  it('a message that cannot go along keeps the tab', async () => {
    await open('antigravity');
    const letGo = holdCopy();
    const going = go();
    await asked();
    tab.says((log) => log.setQueue([WITH_PHOTO]));
    letGo();
    expectKept(await going, '有等待中的訊息帶不過去，所以沒有倒回');
  });

  it.each(PROVIDERS)('a turn that starts is not cut off: %s', async (who) => {
    await open(who, [WAITING]);
    const letGo = holdCopy();
    const going = go();
    await asked();
    tab.says((log) => {
      log.setQueue([]);
      log.setStatus({ state: 'replying' });
    });
    letGo();
    expectKept(await going, '對話又開始工作了，所以沒有倒回');
  });

  it.each(PROVIDERS)('a message on its way to the daemon keeps the tab: %s', async (who) => {
    await open(who);
    const letGo = holdCopy();
    const going = go();
    await asked();
    const taken = hold('chat.command', { outcome: 'queued', position: 1 });
    setDraftText(tab.id, 'just then');
    const sending = sendDraft(tab.id, false);
    letGo();
    expectKept(await going, '有訊息還在路上，所以沒有倒回');
    taken();
    await sending;
  });

  it.each(PROVIDERS)('so does one on its way back to the box: %s', async (who) => {
    await open(who, [WAITING]);
    const letGo = holdCopy();
    const going = go();
    await asked();
    const given = hold('chat.command', { outcome: 'withdrawn', text: WAITING.text, images: [] });
    expect(takeBack(tab.id, WAITING.id)).toBe(true);
    letGo();
    expectKept(await going, '有訊息還在路上，所以沒有倒回');
    given();
    await vi.waitFor(() => expect(readDraft(tab.id).text).toBe('and the tests'));
  });

  it.each(PROVIDERS)('nothing opens once the person closed the tab: %s', async (who) => {
    await open(who);
    const letGo = holdCopy();
    const going = go();
    await asked();
    closeTabByPerson(tab.id);
    letGo();
    await going;
    expect(tabs()).toEqual({});
  });

  it('nor while the pictures of the message are still read', async () => {
    await open('antigravity', [], 1);
    const letGo = hold('chat.image', { mediaType: 'image/png', data: btoa('png') });
    const going = go();
    await vi.waitFor(() => expect(tab.fake.sent('chat.image')).toHaveLength(1));
    closeTabByPerson(tab.id);
    letGo();
    expect(await going).toBe('done');
    expect(tabs()).toEqual({});
  });
});
