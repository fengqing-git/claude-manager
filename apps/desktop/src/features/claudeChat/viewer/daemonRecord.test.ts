import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatHost } from '@/ipc/types';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import {
  addDraftFiles,
  addDraftImages,
  readDraft,
  removeDraftFile,
  removeDraftImage,
  setDraftText,
} from '../draft/draftStore';
import { EMPTY_CHAT_RECORD } from '../hosting/chatRecord';
import { fakeSeam } from '../hosting/hostTestKit';
import { restoreHost } from '../hosting/restoreChat';
import { installHostSeam } from '../hostSeam';
import { readDaemonRecord } from './daemonRecord';
import { startDaemonTab, watchDaemonHost } from './daemonStart';
import { FakeChatClient, freshHost, HELLO } from './daemonTestKit';
import { chatRef, DaemonLog, INSTANCE } from './fixtures/daemonLog';
import { noteWaitingPutBack } from './waitingPutBack';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));

const PNG = btoa(String.fromCharCode(137, 80, 78, 71, 13, 10, 26, 10));
const REWIND = { promptId: 'user-3', ref: 'r-3', text: 'go back here' };

/** A record the app's own engine wrote before 0.1.56, with the fields only it read. */
const v1 = (waiting: unknown[]) => ({
  ...EMPTY_CHAT_RECORD,
  seenSeq: 41,
  launch: { resume: null, fork: false, claim: chatRef().session, mode: 'default', worktree: null },
  cli: '2.1.330',
  session: chatRef().session,
  pane: 'terminal',
  draft: 'half written',
  waiting,
  rewind: REWIND,
});

let fake: FakeChatClient;
let side: ReturnType<typeof fakeSeam>;
let uninstall: () => void;
let tabId = '';

beforeEach(() => {
  let nextUrl = 1;
  URL.createObjectURL = vi.fn(() => `blob:kept-${nextUrl++}`);
  URL.revokeObjectURL = vi.fn();
  useChatStore.setState({ chats: {}, viewers: {} });
  fake = new FakeChatClient()
    .answer('chat.hello', () => HELLO)
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }))
    .answer('chat.command', () => ({ outcome: 'queued', position: 1 }))
    .answer('chat.addImage', () => ({
      id: 'img-up',
      image: { id: 'img-up', mediaType: 'image/png', bytes: 8 },
    }))
    .answer('chatHost.image', () => ({ id: 'kept-1', mediaType: 'image/png', data: PNG }));
  side = fakeSeam(fake as never, '0.1.0');
  uninstall = installHostSeam(side.seam);
  tabId = useTerminalStore.getState().openTab(8, 'claude', '/work', { chat: true });
  side.hosts.set(tabId, 'h1');
});

afterEach(() => {
  uninstall();
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
});

const sends = () =>
  fake.sent('chat.command').map((params) => (params as { action: Record<string, unknown> }).action);

describe('the record of a tab on the daemon’s engine', () => {
  it('reads version 2 as what this window shows, and version 1 with what waited', () => {
    const two = readDaemonRecord({ v: 2, pane: 'chat', draft: 'x', rewind: REWIND, outbox: [] });
    expect(two).toEqual({
      record: { v: 2, pane: 'chat', draft: 'x', cards: [], rewind: REWIND, outbox: [] },
      waiting: [],
    });
    const one = readDaemonRecord(v1([{ id: 'w1', text: 'later', images: [], state: 'waiting' }]));
    expect(one.record).toMatchObject({ v: 2, pane: 'terminal', draft: 'half written' });
    expect(one.waiting).toEqual([{ id: 'w1', text: 'later', images: [], state: 'waiting' }]);
    expect(readDaemonRecord('nonsense').record).toMatchObject({ v: 2, draft: '', pane: null });
  });

  it('hands a version 1 record’s waiting messages to the daemon in order, pictures and all', async () => {
    side.records.set(
      tabId,
      v1([
        { id: 'w1', text: 'first', images: [], state: 'waiting' },
        { id: 'w2', text: 'with a picture', images: ['kept-1'], state: 'waiting' },
      ]),
    );
    await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
    await vi.waitFor(() => expect(sends()).toHaveLength(2));
    expect(sends()).toEqual([
      { kind: 'send', text: 'first', images: [], when: 'queue' },
      { kind: 'send', text: 'with a picture', images: ['img-up'], when: 'queue' },
    ]);
    expect(fake.sent('chatHost.image')).toEqual([{ host: 'h1', image: 'kept-1' }]);
  });

  it('hands nothing on that already went back in the box', async () => {
    side.records.set(tabId, v1([{ id: 'w1', text: 'first', images: [], state: 'waiting' }]));
    noteWaitingPutBack(tabId);
    await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
    await new Promise((resolve) => setTimeout(resolve, 10));
    expect(sends()).toEqual([]);
  });

  it('is written as version 2: the box, the pane, a rewind half done, what waits to go in', async () => {
    await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
    fake.watch.push('opened', new DaemonLog().opened());
    setDraftText(tabId, 'still typing');
    useChatStore.getState().setPendingRewind(tabId, REWIND);
    await vi.waitFor(() =>
      expect(side.records.get(tabId)).toEqual({
        v: 2,
        pane: 'chat',
        draft: 'still typing',
        cards: [],
        rewind: REWIND,
        outbox: [],
      }),
    );
  });

  it('is written at once when the box comes to hold words, and when it holds none again', async () => {
    await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
    fake.watch.push('opened', new DaemonLog().opened());
    await vi.waitFor(() => expect(side.records.get(tabId)).toMatchObject({ draft: '' }));
    const last = () => side.patches.at(-1);
    // The daemon holds a sub-session's report back while there are words in the box.
    setDraftText(tabId, 'w');
    expect(last()).toMatchObject({ isImmediate: true, value: { draft: 'w' } });
    // More words go once typing stops.
    setDraftText(tabId, 'wait');
    expect(last()).toMatchObject({ value: { draft: 'w' } });
    await vi.waitFor(() => expect(last()).toMatchObject({ value: { draft: 'wait' } }));
    expect(last()?.isImmediate).toBe(false);
    setDraftText(tabId, '');
    expect(last()).toMatchObject({ isImmediate: true, value: { draft: '' } });
    setDraftText(tabId, ' ');
    expect(last()).toMatchObject({ isImmediate: true, value: { draft: ' ' } });
    expect(last()?.value).not.toHaveProperty('hasAttachments');
  });

  it('says at once that the box holds pictures or files, and when it holds none again', async () => {
    await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
    fake.watch.push('opened', new DaemonLog().opened());
    await vi.waitFor(() => expect(side.records.get(tabId)).toMatchObject({ draft: '' }));
    const last = () => side.patches.at(-1);
    const image = { id: 'i1', ext: 'png', preview: 'blob:i1', file: new Blob(['x']) };
    addDraftImages(tabId, [image]);
    expect(last()).toMatchObject({ isImmediate: true, value: { draft: '', hasAttachments: true } });
    removeDraftImage(tabId, 'i1');
    expect(last()).toMatchObject({ isImmediate: true, value: { draft: '' } });
    expect(last()?.value).not.toHaveProperty('hasAttachments');
    addDraftFiles(tabId, [{ id: 'f1', name: 'notes.txt', file: new Blob(['x']) }]);
    expect(last()).toMatchObject({ isImmediate: true, value: { hasAttachments: true } });
    // Words written beside it change nothing the daemon goes by: they wait for typing to stop.
    const count = side.patches.length;
    setDraftText(tabId, 'see');
    expect(side.patches).toHaveLength(count);
    await vi.waitFor(() => expect(last()).toMatchObject({ value: { draft: 'see' } }));
    expect(last()).toMatchObject({ isImmediate: false, value: { hasAttachments: true } });
    // The box still holds words: the flag goes once typing stops.
    removeDraftFile(tabId, 'f1');
    await vi.waitFor(() => expect(last()?.value).not.toHaveProperty('hasAttachments'));
    expect(last()?.isImmediate).toBe(false);
    // A record from before the flag reads as one without it.
    expect(readDaemonRecord({ v: 2, pane: 'chat', draft: '' }).record).not.toHaveProperty(
      'hasAttachments',
    );
    expect(readDaemonRecord(last()?.value).record).not.toHaveProperty('hasAttachments');
    expect(readDaemonRecord({ v: 2, draft: '', hasAttachments: true }).record).toMatchObject({
      hasAttachments: true,
    });
  });
});

describe('putting a tab on the daemon’s engine back', () => {
  const host = (patch: Partial<ChatHost> = {}): ChatHost => ({
    ...freshHost('h1', INSTANCE),
    appVersion: '0.1.0',
    engine: 'daemon',
    chat: chatRef(),
    terminal: {
      state: { kind: 'running' },
      first: 0,
      next: 10,
      size: { cols: 100, rows: 30 },
      hasViewer: false,
    },
    ...patch,
  });

  it('puts the box back, and the pane and the rewind once the chat shows', async () => {
    side.records.set(tabId, {
      v: 2,
      pane: 'terminal',
      draft: 'was typing',
      cards: [],
      rewind: REWIND,
      outbox: [{ kind: 'message', text: 'from the parent' }],
    });
    restoreHost(tabId, host());
    expect(readDraft(tabId).text).toBe('was typing');
    await watchDaemonHost(tabId, fake as never, host());
    fake.watch.push('opened', new DaemonLog().opened());
    expect(useChatStore.getState().chats[tabId]).toMatchObject({
      phase: 'active',
      pane: 'terminal',
      pendingRewind: REWIND,
    });
  });

  it('says once, when the chat shows, that the box’s pictures and files were not kept', async () => {
    const record = { v: 2, pane: 'chat', draft: 'look at', cards: [], rewind: null, outbox: [] };
    side.records.set(tabId, { ...record, hasAttachments: true });
    restoreHost(tabId, host());
    await watchDaemonHost(tabId, fake as never, host());
    const log = new DaemonLog();
    fake.watch.push('opened', log.opened());
    const said = () =>
      useChatStore
        .getState()
        .chats[tabId]?.items.filter((item) => item.kind === 'notice' && item.detail === 'notKept');
    expect(said()).toMatchObject([{ code: 'file_failed' }]);
    log.setStatus({ state: 'replying' });
    fake.watch.push('events', log.batch());
    expect(said()).toHaveLength(1);
    expect(readDraft(tabId).text).toBe('look at');
  });

  it('leaves a host that ended to a resume, its box back where it was', () => {
    side.records.set(tabId, {
      v: 2,
      pane: 'chat',
      draft: 'unsent',
      cards: [],
      rewind: null,
      outbox: [],
    });
    restoreHost(tabId, host({ state: { kind: 'ended', endedBy: 'daemon_restarted' } }));
    expect(readDraft(tabId).text).toBe('unsent');
    expect(useChatStore.getState().viewers[tabId]).toBeUndefined();
    expect(fake.watches).toEqual([]);
  });

  it('puts a tab the app’s own engine ran before the update back to be carried on here', async () => {
    side.records.set(
      tabId,
      v1([{ id: 'w1', text: 'still to send', images: [], state: 'waiting' }]),
    );
    const before = {
      ...freshHost('h1', INSTANCE),
      state: { kind: 'ended', endedBy: 'daemon_restarted' },
    } as ChatHost;
    restoreHost(tabId, before);
    await vi.waitFor(() => expect(readDraft(tabId).text).toContain('still to send'));
    expect(readDraft(tabId).text).toContain('half written');
    expect(useChatStore.getState().viewers[tabId]).toBeUndefined();
    expect(fake.sent('chat.start')).toEqual([]);
    // Carried on, it starts on the daemon's engine and takes its session up.
    await startDaemonTab(tabId, fake as never, freshHost('h2', INSTANCE), {
      resume: chatRef().session,
    });
    expect(fake.sent('chat.start')[0]).toMatchObject({
      host: 'h2',
      resume: { session: chatRef().session, isFork: false },
    });
  });
});
