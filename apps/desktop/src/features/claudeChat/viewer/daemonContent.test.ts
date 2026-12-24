import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ItemBody } from '@/gen/proto';
import { i18n } from '@/i18n';
import { DaemonError } from '@/ipc/errors';
import { showToast } from '@/ui/Toast';
import { withAttachments } from '../attachmentNote';
import { useChatStore } from '../chatStore';
import { forgetChat } from '../chatTabs';
import { MAX_PROMPT_CHARS } from '../composerFiles';
import { sendDraft } from '../composerSend';
import {
  addDraftFiles,
  addDraftImages,
  readDraft,
  removeDraftImage,
  setDraftText,
} from '../draft/draftStore';
import { keepDraft } from '../draft/keptDrafts';
import { releaseImage } from '../kit/imageBlobs';
import { takeBack, takeBackAll } from '../queue/waitingQueue';
import { FILE_PART_BYTES } from './daemonContent';
import { startDaemonTab } from './daemonStart';
import { FakeChatClient, freshHost } from './daemonTestKit';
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
vi.mock('@/ui/Toast', async (original) => ({
  ...(await original<typeof import('@/ui/Toast')>()),
  showToast: vi.fn(),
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
  await startDaemonTab(tabId, fake as never, freshHost('h1', INSTANCE), {});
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
  const inBox = (id: string) => ({ id, ext: 'png', preview: `blob:${id}`, file: png });
  const inQueue = (id: string) => ({
    id,
    mediaType: 'image/png' as const,
    bytes: 6,
    thumbnail: 'AAAA',
  });
  const waiting = (id: string, images: readonly string[]) => ({
    id,
    key: `send-${id}`,
    text: id,
    images: images.map(inQueue),
    isFailed: false,
  });

  it('sends this window’s picture up first, and shows it from this window', async () => {
    fake
      .answer('chat.addImage', () => ({
        id: 'img-1',
        image: { id: 'img-1', mediaType: 'image/png', bytes: 9 },
      }))
      .answer('chat.command', () => ({ outcome: 'done' }));
    fake.watch.push('opened', log.opened());
    addDraftImages(tabId, [inBox('local')]);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(releaseImage).toHaveBeenCalledWith('blob:local');
    expect(fake.sent('chat.addImage')).toEqual([{ instance: INSTANCE, data: btoa('png-bytes') }]);
    expect(fake.sent('chat.command')[0]).toMatchObject({
      action: { kind: 'send', text: '', images: ['img-1'] },
    });
    log.add('user-1', {
      ...(userBody('') as object),
      images: [{ id: 'img-1', mediaType: 'image/png', bytes: 9 }],
    } as ItemBody);
    fake.watch.push('events', log.batch());
    expect(chat()?.items[0]).toMatchObject({ kind: 'user', images: ['blob:image/png:9'] });
  });

  it('leaves the box’s thumbnail of one that did not go as the tab closes, its own let go', async () => {
    fake
      .answer('chat.addImage', () => ({ id: 'img-1', image: inQueue('img-1') }))
      .answer('chat.command', () => {
        throw new DaemonError({ code: 'not_found', message: 'gone' });
      });
    log.add('user-1', userBody('before'));
    fake.watch.push('opened', log.opened());
    addDraftImages(tabId, [inBox('local')]);
    expect(await sendDraft(tabId)).toBe('kept');
    expect(readDraft(tabId).images).toMatchObject([{ preview: 'blob:local' }]);
    keepDraft(tabId);
    forgetChat(tabId);
    expect(releaseImage).toHaveBeenCalledWith('blob:image/png:9');
    expect(releaseImage).not.toHaveBeenCalledWith('blob:local');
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
    // One of a kind the app does not take would never come.
    const other = { id: 'heic-img', mediaType: 'unknown' as const, bytes: 4 };
    log.add('user-2', { ...(userBody('and this') as object), images: [other] } as ItemBody);
    fake.watch.push('events', log.batch());
    expect(fake.sent('chat.image')).toHaveLength(1);
  });

  it('fetches it again when the same conversation opens in another tab', async () => {
    fake.answer('chat.image', () => ({ mediaType: 'image/jpeg', data: btoa('jpeg') }));
    log.add('user-1', {
      ...(userBody('from the record') as object),
      images: [{ id: 'record-img', mediaType: 'image/jpeg', bytes: 4 }],
    } as ItemBody);
    const isShown = () =>
      vi.waitFor(() => expect(chat()?.items[0]).toMatchObject({ images: ['blob:image/jpeg:4'] }));
    fake.watch.push('opened', log.opened());
    await isShown();
    forgetChat(tabId);
    releaseChatHost(tabId);
    useTerminalStore.getState().closeTab(tabId);
    tabId = useTerminalStore.getState().openTab(6, 'claude', '/work', { chat: true });
    await startDaemonTab(tabId, fake as never, freshHost('h2', INSTANCE), {});
    fake.watch.push('opened', log.opened());
    await isShown();
    expect(fake.sent('chat.image')).toHaveLength(2);
  });

  it('fetches one that did not come again after a while', async () => {
    let isUp = false;
    fake.answer('chat.image', () => {
      if (!isUp) throw new DaemonError({ code: 'instance_not_running', message: 'starting' });
      return { mediaType: 'image/jpeg', data: btoa('jpeg') };
    });
    log.add('user-1', {
      ...(userBody('from the record') as object),
      images: [{ id: 'late-img', mediaType: 'image/jpeg', bytes: 4 }],
    } as ItemBody);
    vi.useFakeTimers();
    try {
      fake.watch.push('opened', log.opened());
      await vi.advanceTimersByTimeAsync(100);
      expect(fake.sent('chat.image')).toHaveLength(1);
      isUp = true;
      await vi.advanceTimersByTimeAsync(2_000);
      expect(fake.sent('chat.image')).toHaveLength(2);
      expect(chat()?.items[0]).toMatchObject({ images: ['blob:image/jpeg:4'] });
    } finally {
      vi.useRealTimers();
    }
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
    expect(showToast).not.toHaveBeenCalled();
  });

  it('says how many pictures of a queued message did not come back with its words', async () => {
    const images = ['a-img', 'b-img'].map((id) => ({
      id,
      mediaType: 'image/png' as const,
      bytes: 6,
      thumbnail: 'AAAA',
    }));
    fake
      .answer('chat.image', (params) => {
        if ((params as { image: string }).image === 'b-img') throw new Error('gone');
        return { mediaType: 'image/png', data: btoa('queued') };
      })
      .answer('chat.command', () => ({ outcome: 'withdrawn', text: 'look', images }));
    log.queue = [{ id: 'q1', key: 'send-1', text: 'look', images, isFailed: false }];
    fake.watch.push('opened', log.opened());
    expect(takeBack(tabId, 'q1')).toBe(true);
    await vi.waitFor(() => expect(showToast).toHaveBeenCalledTimes(1));
    expect(showToast).toHaveBeenCalledWith(
      expect.objectContaining({ title: i18n.t('chat.queue.imagesLost', { count: 1 }) }),
    );
    expect(readDraft(tabId)).toMatchObject({ text: 'look', images: [{ ext: 'png' }] });
  });

  it('brings back its own though the daemon let go of them, and says how many are lost', async () => {
    fake
      .answer('chat.addImage', () => ({ id: 'own', image: inQueue('own') }))
      .answer('chat.command', (params) =>
        (params as { action: { kind: string } }).action.kind === 'send'
          ? { outcome: 'queued', position: 1 }
          : { outcome: 'withdrawn', text: 'look', images: [] },
      );
    fake.watch.push('opened', log.opened());
    addDraftImages(tabId, [inBox('a')]);
    setDraftText(tabId, 'look');
    expect(await sendDraft(tabId)).toBe('queued');
    log.setQueue([waiting('q1', ['own', 'from-the-phone'])]);
    fake.watch.push('events', log.batch());
    expect(takeBack(tabId, 'q1')).toBe(true);
    await vi.waitFor(() => expect(showToast).toHaveBeenCalledTimes(1));
    expect(readDraft(tabId)).toMatchObject({ text: 'look', images: [{ file: png }] });
    expect(showToast).toHaveBeenCalledWith(
      expect.objectContaining({ title: i18n.t('chat.queue.imagesLost', { count: 1 }) }),
    );
  });

  describe('of messages still on their way back', () => {
    const queued = [waiting('q1', ['a', 'b', 'c']), waiting('q2', ['d', 'e', 'f'])];
    const words = [waiting('w1', []), waiting('w2', [])];
    let answer = () => {};

    beforeEach(() => {
      const heard = new Promise<void>((resolve) => {
        answer = resolve;
      });
      fake
        .answer('chat.image', () => ({ mediaType: 'image/png', data: btoa('queued') }))
        .answer('chat.command', async (params) => {
          const { entry } = (params as { action: { entry: string } }).action;
          await heard;
          const { text, images } = [...queued, ...words].find(({ id }) => id === entry) ?? {
            text: '',
          };
          return { outcome: 'withdrawn', text, images };
        });
      log.queue = queued;
      fake.watch.push('opened', log.opened());
    });

    it('takes no second message the box will have no room for', async () => {
      expect(takeBack(tabId, 'q1')).toBe(true);
      expect(takeBack(tabId, 'q2')).toBe(false);
      expect(takeBackAll(tabId)).toBe(0);
      expect(fake.sent('chat.command')).toHaveLength(1);
      answer();
      await vi.waitFor(() => expect(readDraft(tabId).images).toHaveLength(3));
      expect(readDraft(tabId).text).toBe('q1');
      expect(showToast).not.toHaveBeenCalled();

      // Sent or removed, they make room again.
      readDraft(tabId).images.forEach(({ id }) => {
        removeDraftImage(tabId, id);
      });
      expect(takeBack(tabId, 'q2')).toBe(true);
      await vi.waitFor(() => expect(readDraft(tabId).images).toHaveLength(3));
    });

    it('takes back words alone, though the box has no room left by then', async () => {
      log.queue = [...queued.slice(0, 1), ...words, ...queued.slice(1)];
      fake.watch.push('opened', log.opened());
      expect(takeBack(tabId, 'q1')).toBe(true);
      addDraftImages(tabId, ['x', 'y', 'z'].map(inBox));
      expect(takeBack(tabId, 'w1')).toBe(true);
      // Up to the next one with pictures.
      expect(takeBackAll(tabId)).toBe(1);
      expect(takeBack(tabId, 'q2')).toBe(false);
      answer();
      await vi.waitFor(() =>
        expect(readDraft(tabId).text.split('\n').sort()).toEqual(['q1', 'w1', 'w2']),
      );
    });

    it('says how many found no room beside those added meanwhile', async () => {
      expect(takeBack(tabId, 'q1')).toBe(true);
      addDraftImages(tabId, ['x', 'y', 'z'].map(inBox));
      answer();
      await vi.waitFor(() => expect(readDraft(tabId).images).toHaveLength(5));
      expect(readDraft(tabId).text).toBe('q1');
      expect(showToast).toHaveBeenCalledWith(
        expect.objectContaining({ title: i18n.t('chat.queue.imagesLost', { count: 1 }) }),
      );
    });
  });

  it('says how many of a message that did not go found no room beside those added meanwhile', async () => {
    let refuse = () => {};
    const heard = new Promise<void>((resolve) => {
      refuse = resolve;
    });
    fake
      .answer('chat.addImage', () => ({ id: 'img-1', image: inQueue('img-1') }))
      .answer('chat.command', async () => {
        await heard;
        throw new DaemonError({ code: 'not_found', message: 'gone' });
      });
    fake.watch.push('opened', log.opened());
    addDraftImages(tabId, ['a', 'b', 'c'].map(inBox));
    const sending = sendDraft(tabId);
    addDraftImages(tabId, ['x', 'y', 'z'].map(inBox));
    refuse();
    expect(await sending).toBe('kept');
    expect(readDraft(tabId).images.map(({ id }) => id)).toEqual(['a', 'b', 'c', 'x', 'y']);
    expect(showToast).toHaveBeenCalledWith(
      expect.objectContaining({ title: i18n.t('chat.queue.imagesLost', { count: 1 }) }),
    );
  });
});

describe('files', () => {
  const FOLDER = '/home/claude/.cache/cm/attachments';
  const file = (name: string, content: string) => ({
    id: `local-${name}`,
    name,
    file: new Blob([content]),
  });
  /** Each file written where its own name says; the message goes through. */
  const takeFiles = () =>
    fake
      .answer('chat.addFile', (params) => {
        const { name } = params as { name: string };
        return { id: name, path: `${FOLDER}/${name}` };
      })
      .answer('chat.command', () => ({ outcome: 'done' }));

  beforeEach(() => {
    fake.watch.push('opened', log.opened());
  });

  it('writes each file first, then names them after the words, with the note', async () => {
    takeFiles();
    setDraftText(tabId, ' read these ');
    addDraftFiles(tabId, [file('a.pdf', 'pdf-bytes'), file('b.xlsx', 'sheet')]);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(fake.sent('chat.addFile')).toEqual([
      { instance: INSTANCE, name: 'a.pdf', data: btoa('pdf-bytes') },
      { instance: INSTANCE, name: 'b.xlsx', data: btoa('sheet') },
    ]);
    expect(fake.sent('chat.command')).toEqual([
      expect.objectContaining({
        action: {
          kind: 'send',
          text: withAttachments('read these', [`${FOLDER}/a.pdf`, `${FOLDER}/b.xlsx`]),
          images: [],
          when: 'queue',
        },
      }),
    ]);
    expect(readDraft(tabId)).toMatchObject({ text: '', files: [] });
  });

  it('sends files alone, an empty one too', async () => {
    takeFiles();
    addDraftFiles(tabId, [file('empty.log', '')]);
    expect(await sendDraft(tabId)).toBe('sent');
    expect(fake.sent('chat.addFile')).toEqual([
      { instance: INSTANCE, name: 'empty.log', data: '' },
    ]);
    expect(fake.sent('chat.command')[0]).toMatchObject({
      action: { kind: 'send', text: withAttachments('', [`${FOLDER}/empty.log`]) },
    });
  });

  it('writes a large file in parts, each going on from where the last one got to', async () => {
    const total = 2 * FILE_PART_BYTES + 3;
    let received = 0;
    fake
      .answer('chat.addFile', (params) => {
        received += atob((params as { data: string }).data).length;
        return received < total
          ? { id: 'up-1', next: received }
          : { id: 'up-1', path: `${FOLDER}/big.zip` };
      })
      .answer('chat.command', () => ({ outcome: 'done' }));
    const big = new Blob([new Uint8Array(total)]);
    addDraftFiles(tabId, [{ id: 'local', name: 'big.zip', file: big }]);
    expect(await sendDraft(tabId)).toBe('sent');
    const parts = (fake.sent('chat.addFile') as { data: string }[]).map(({ data, ...part }) => ({
      ...part,
      bytes: atob(data).length,
    }));
    const part = { instance: INSTANCE, name: 'big.zip', total };
    expect(parts).toStrictEqual([
      { ...part, offset: 0, bytes: FILE_PART_BYTES },
      { ...part, offset: FILE_PART_BYTES, upload: 'up-1', bytes: FILE_PART_BYTES },
      { ...part, offset: 2 * FILE_PART_BYTES, upload: 'up-1', bytes: 3 },
    ]);
    expect(fake.sent('chat.command')[0]).toMatchObject({
      action: { text: withAttachments('', [`${FOLDER}/big.zip`]) },
    });
  });

  it('keeps the whole draft and says so when a file is not taken', async () => {
    fake
      .answer('chat.addImage', () => ({
        id: 'img-1',
        image: { id: 'img-1', mediaType: 'image/png', bytes: 3 },
      }))
      .answer('chat.addFile', () => {
        throw new Error('the account is not running');
      })
      .answer('chat.command', () => ({ outcome: 'done' }));
    setDraftText(tabId, 'read this');
    const png = new Blob(['png'], { type: 'image/png' });
    addDraftImages(tabId, [{ id: 'local-png', ext: 'png', preview: 'blob:local', file: png }]);
    addDraftFiles(tabId, [file('a.pdf', 'pdf-bytes')]);
    expect(await sendDraft(tabId)).toBe('kept');
    expect(fake.sent('chat.command')).toEqual([]);
    expect(readDraft(tabId)).toMatchObject({
      text: 'read this',
      images: [{ id: 'local-png' }],
      files: [{ name: 'a.pdf' }],
    });
    expect(chat()?.items.at(-1)).toMatchObject({ kind: 'notice', code: 'file_failed' });
  });

  it('says the sandbox is out of disk space, and keeps the draft', async () => {
    fake.answer('chat.addFile', () => {
      throw new DaemonError({ code: 'not_enough_disk', message: 'no space left' });
    });
    setDraftText(tabId, 'read this');
    addDraftFiles(tabId, [file('a.pdf', 'pdf-bytes')]);
    expect(await sendDraft(tabId)).toBe('kept');
    expect(fake.sent('chat.command')).toEqual([]);
    expect(readDraft(tabId)).toMatchObject({ text: 'read this', files: [{ name: 'a.pdf' }] });
    expect(chat()?.items.at(-1)).toMatchObject({ kind: 'notice', code: 'disk_full' });
  });

  it('keeps the draft rather than cut it when words, paths and note run too long', async () => {
    takeFiles();
    // The words and the path fit; with the note they do not.
    const text = 'x'.repeat(MAX_PROMPT_CHARS - 100);
    setDraftText(tabId, text);
    addDraftFiles(tabId, [file('a.pdf', 'pdf-bytes')]);
    expect(await sendDraft(tabId)).toBe('kept');
    expect(fake.sent('chat.command')).toEqual([]);
    expect(readDraft(tabId)).toMatchObject({ text, files: [{ name: 'a.pdf' }] });
    expect(chat()?.items.at(-1)).toMatchObject({ kind: 'notice', code: 'message_too_long' });
  });
});

describe('the note after files', () => {
  const path = '/home/claude/.cache/cm/attachments/a.pdf';
  const sent = (words: string) => withAttachments(words, [path]);
  const shown = (words: string) => `${words}\n- ${path}`;
  const entry = (id: string, words: string) => ({
    id,
    key: `send-${id}`,
    text: sent(words),
    images: [],
    isFailed: false,
  });

  it('shows in neither the conversation nor the list of what waits', () => {
    log.add('user-1', userBody(sent('look')));
    log.queue = [entry('q1', 'then')];
    fake.watch.push('opened', log.opened());
    expect(chat()?.items[0]).toMatchObject({ kind: 'user', text: shown('look') });
    expect(chat()?.waiting).toMatchObject([{ text: shown('then') }]);
  });

  it('goes again with a message that lists attached files, though none go up now', async () => {
    fake.answer('chat.command', () => ({ outcome: 'done' }));
    fake.watch.push('opened', log.opened());
    setDraftText(tabId, shown('again'));
    expect(await sendDraft(tabId)).toBe('sent');
    expect(fake.sent('chat.addFile')).toEqual([]);
    expect(fake.sent('chat.command')[0]).toMatchObject({ action: { text: sent('again') } });

    // The note counts toward the length here too.
    const long = shown('x'.repeat(MAX_PROMPT_CHARS - 100));
    setDraftText(tabId, long);
    expect(await sendDraft(tabId)).toBe('kept');
    expect(fake.sent('chat.command')).toHaveLength(1);
    expect(readDraft(tabId).text).toBe(long);
    expect(chat()?.items.at(-1)).toMatchObject({ kind: 'notice', code: 'message_too_long' });
  });

  it('does not come back into the box with what is taken back, one or all', async () => {
    const queued = [entry('q1', 'first'), entry('q2', 'second'), entry('q3', 'third')];
    fake.answer('chat.command', (params) => {
      const { action } = params as { action: { entry: string } };
      const text = queued.find((each) => each.id === action.entry)?.text;
      return { outcome: 'withdrawn', text, images: [] };
    });
    log.queue = queued;
    fake.watch.push('opened', log.opened());
    expect(takeBack(tabId, 'q1')).toBe(true);
    await vi.waitFor(() => expect(readDraft(tabId).text).toBe(shown('first')));
    setDraftText(tabId, '');
    expect(takeBackAll(tabId)).toBe(2);
    await vi.waitFor(() =>
      expect(readDraft(tabId).text).toBe(`${shown('second')}\n${shown('third')}`),
    );
  });
});
