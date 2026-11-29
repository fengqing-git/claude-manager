import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ItemBody } from '@/gen/proto';
import { forgetChat } from '../bridgeSession';
import { useChatStore } from '../chatStore';
import { sendDraft } from '../composerSend';
import { addDraftImages, readDraft } from '../draft/draftStore';
import { takeBack } from '../queue/waitingQueue';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost, HELLO_ON } from './daemonTestKit';
import { engineSwitchOf } from './engineSwitch';
import { chatRef, DaemonLog, INSTANCE } from './fixtures/daemonLog';
import { toolBody, userBody } from './fixtures/messages';

vi.mock('@/features/terminal/terminalRegistry', () => ({
  terminalSizeOf: () => null,
  readTerminalTail: () => '',
  inputTerminal: vi.fn(),
}));
vi.mock('../kit/imageBlobs', () => ({
  imageUrl: (blob: Blob) => `blob:${blob.type}:${blob.size}`,
  releaseImage: vi.fn(),
  imageBlob: () => null,
}));

let tabId = '';
let fake: FakeChatClient;
let log: DaemonLog;
const chat = () => useChatStore.getState().chats[tabId];

beforeEach(async () => {
  useChatStore.setState({ chats: {}, viewers: {} });
  fake = new FakeChatClient()
    .answer('chat.start', () => ({ chat: chatRef(), host: 'h1' }))
    .answer('chat.ask', () => ({ replies: [] }));
  tabId = useTerminalStore.getState().openTab(6, 'claude', '/work', { chat: true });
  await startDaemonTab(
    tabId,
    fake as never,
    freshHost('h1', INSTANCE),
    {},
    engineSwitchOf(HELLO_ON as never),
  );
  log = new DaemonLog();
});

afterEach(() => {
  forgetChat(tabId);
  releaseChatHost(tabId);
  useTerminalStore.getState().closeTab(tabId);
});

describe('what items hold only part of', () => {
  it('fetches an answer past 64 KiB whole, page by page, once it stops streaming', async () => {
    const start = 'a'.repeat(1000);
    const whole = `${start}${'b'.repeat(2000)}`;
    const pages: Record<number, { text: string; next?: number }> = {
      0: { text: whole.slice(0, 1500), next: 1500 },
      1500: { text: whole.slice(1500) },
    };
    fake.answer('chat.itemText', (params) => pages[(params as { offset: number }).offset]);
    const body: ItemBody = { kind: 'assistant', text: start, textTotal: 3000, isStreaming: true };
    log.add('assistant-1', body);
    fake.watch.push('opened', log.opened());
    // Still streaming: nothing is fetched yet.
    expect(fake.sent('chat.itemText')).toEqual([]);
    log.change('assistant-1', () => ({ ...body, isStreaming: false }));
    fake.watch.push('events', log.batch());
    await vi.waitFor(() => expect(chat()?.items[0]).toMatchObject({ text: whole }));
    expect(fake.sent('chat.itemText')).toEqual([
      { chat: chatRef(), item: 'assistant-1', offset: 0 },
      { chat: chatRef(), item: 'assistant-1', offset: 1500 },
    ]);
  });

  it('fetches a finished tool’s long output, and a permission’s whole detail', async () => {
    fake.answer('chat.itemText', (params) => ({
      text: (params as { item: string }).item === 'tool-1' ? 'all of the output' : 'rm -rf build',
    }));
    log.add('tool-1', {
      ...toolBody('call-1', 'Bash', 'command', { command: 'ls' }),
      state: 'done',
      output: 'all … output',
      outputTotal: 17,
    });
    log.add('request-2', {
      kind: 'card',
      ask: {
        kind: 'permission',
        tool: 'Bash',
        subject: 'rm',
        options: [],
        detail: 'rm -rf',
        detailTotal: 12,
      },
      state: { state: 'pending' },
    });
    fake.watch.push('opened', log.opened());
    await vi.waitFor(() =>
      expect(chat()?.items.find((item) => item.id === 'tool-1')).toMatchObject({
        output: 'all of the output',
      }),
    );
    await vi.waitFor(() =>
      expect(chat()?.items.find((item) => item.id === 'request-2')).toMatchObject({
        input: { command: 'rm -rf build' },
      }),
    );
  });
});

describe('pictures', () => {
  const png = new Blob(['png-bytes'], { type: 'image/png' });

  it('sends this window’s picture up first, and shows it from this window', async () => {
    fake
      .answer('chat.addImage', () => ({
        id: 'img-1',
        image: { id: 'img-1', mediaType: 'image/png', bytes: 9 },
      }))
      .answer('chat.command', () => ({ outcome: 'done' }));
    fake.watch.push('opened', log.opened());
    addDraftImages(tabId, [{ id: 'local', ext: 'png', preview: 'blob:local', file: png }]);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(fake.sent('chat.addImage')).toEqual([{ instance: INSTANCE, data: btoa('png-bytes') }]);
    expect(fake.sent('chat.command')[0]).toMatchObject({
      action: { kind: 'send', text: '', images: ['img-1'] },
    });
    log.add('user-1', {
      ...(userBody('') as object),
      images: [{ id: 'img-1', mediaType: 'image/png', bytes: 9 }],
    } as ItemBody);
    fake.watch.push('events', log.batch());
    expect(chat()?.items[0]).toMatchObject({ kind: 'user', images: ['blob:local'] });
  });

  it('fetches the original of a picture from elsewhere that came with no thumbnail', async () => {
    fake.answer('chat.image', () => ({ mediaType: 'image/jpeg', data: btoa('jpeg') }));
    log.add('user-1', {
      ...(userBody('from the phone') as object),
      images: [{ id: 'phone-img', mediaType: 'image/jpeg', bytes: 4 }],
    } as ItemBody);
    fake.watch.push('opened', log.opened());
    await vi.waitFor(() =>
      expect(chat()?.items[0]).toMatchObject({ images: ['blob:image/jpeg:4'] }),
    );
    expect(fake.sent('chat.image')).toEqual([{ chat: chatRef(), image: 'phone-img', offset: 0 }]);
  });

  it('brings a queued message’s pictures back to the box when it is taken back', async () => {
    fake
      .answer('chat.image', () => ({ mediaType: 'image/png', data: btoa('queued') }))
      .answer('chat.command', () => ({
        outcome: 'withdrawn',
        text: 'look',
        images: [{ id: 'q-img', mediaType: 'image/png', bytes: 6, thumbnail: 'AAAA' }],
      }));
    log.queue = [
      {
        id: 'q1',
        key: 'send-1',
        text: 'look',
        images: [{ id: 'q-img', mediaType: 'image/png', bytes: 6, thumbnail: 'AAAA' }],
        isFailed: false,
      },
    ];
    fake.watch.push('opened', log.opened());
    expect(takeBack(tabId, 'q1')).toBe(true);
    await vi.waitFor(() => expect(readDraft(tabId).images).toHaveLength(1));
    expect(readDraft(tabId)).toMatchObject({ text: 'look' });
    expect(readDraft(tabId).images[0]?.file.size).toBe(6);
  });
});
