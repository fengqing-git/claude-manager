import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { createRef } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { releaseChatHost } from '@/features/terminal/chatHosts';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { FileDropEvent } from '@/ipc/client';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { withAttachments } from './attachmentNote';
import { Composer, type ComposerHandle } from './Composer';
import { useChatStore } from './chatStore';
import { forgetChat } from './chatTabs';
import { readDraft, restoreDraft } from './draft/draftStore';
import { INSTANCE } from './viewer/fixtures/daemonLog';
import { openPlayedChat, type PlayedChat } from './viewer/fixtures/playedChat';

vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));
vi.mock('@/features/terminal/terminalRegistry', async (original) => ({
  ...(await original<typeof import('@/features/terminal/terminalRegistry')>()),
  inputTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  terminalSizeOf: () => null,
}));
vi.mock('./worktree/worktreeLaunch', async (original) => ({
  ...(await original<typeof import('./worktree/worktreeLaunch')>()),
  worktreeToStart: vi.fn(async () => null),
  waitForPrompt: vi.fn(async () => true),
}));
vi.mock('./chatActions', () => ({
  stopTurn: vi.fn(),
  refreshUsage: vi.fn(),
  showChatPane: vi.fn(),
  refreshContext: vi.fn(),
  refreshMcp: vi.fn(),
  reconnectMcp: vi.fn(),
}));
vi.mock('./modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));

let TAB = '';
let chat: PlayedChat;
/** Where the stand-in daemon writes the `n`th file it takes. */
const written = (n: number, name: string) => `/home/claude/files/file-${n}/${name}`;

const pdf = (name = 'report.pdf') => new File(['pdf'], name, { type: 'application/pdf' });
const photo = () => new File(['x'], 'x.png', { type: 'image/png' });

const field = () => screen.getByRole('textbox') as HTMLTextAreaElement;
const paste = (...files: File[]) => fireEvent.paste(field(), { clipboardData: { files } });
const chips = () => {
  const list = screen.queryByRole('list', { name: '已加入的檔案' });
  if (!list) return [];
  return within(list)
    .getAllByRole('listitem')
    .map((chip) => chip.textContent);
};
const sends = () => chat.sent('send');

async function mount(options: Parameters<typeof renderWithProviders>[1] = {}) {
  const ref = createRef<ComposerHandle>();
  const rendered = renderWithProviders(<Composer tabId={TAB} ref={ref} />, options);
  await screen.findByRole('textbox');
  return { ...rendered, ref };
}

/** A pasted file whose bytes come only when the test says it cannot be read. */
function slowUnreadable(name: string) {
  const file = pdf(name);
  let fail = () => {};
  file.arrayBuffer = () =>
    new Promise<ArrayBuffer>((_, reject) => {
      fail = () => reject(new DOMException('gone', 'NotReadableError'));
    });
  return { file, fail: () => act(async () => fail()) };
}

/** A box whose next dropped path is read only once the test hands over how that went. */
async function mountForSlowDrop() {
  let drop: (event: FileDropEvent) => void = () => {};
  let arrive: (bytes: Blob) => void = () => {};
  let fail: (error: Error) => void = () => {};
  const connection = createMockConnection({ live: false, latency: 0 });
  Object.assign(connection.host, {
    onFileDrop(listener: (event: FileDropEvent) => void) {
      drop = listener;
      return () => {};
    },
    readDroppedFile: () =>
      new Promise<Blob>((resolve, reject) => {
        arrive = resolve;
        fail = reject;
      }),
  });
  await mount({ connection });
  return {
    drop(name: string) {
      const path = `/Users/me/Desktop/${name}`;
      act(() => drop({ phase: 'drop', files: [{ path, file: null, name }] }));
    },
    arrive: (bytes: Blob) => act(async () => arrive(bytes)),
    fail: (error: Error) => act(async () => fail(error)),
  };
}

const big = (name: string, type: string, megabytes: number) => {
  const file = new File(['x'], name, { type });
  Object.defineProperty(file, 'size', { value: megabytes * 1024 * 1024 + 1 });
  return file;
};

beforeEach(async () => {
  vi.clearAllMocks();
  toastQueue.clear();
  URL.createObjectURL = vi.fn(() => 'blob:preview');
  URL.revokeObjectURL = vi.fn();
  chat = await openPlayedChat();
  TAB = chat.tabId;
});

afterEach(() => {
  forgetChat(TAB);
  releaseChatHost(TAB);
  useTerminalStore.getState().closeTab(TAB);
});

describe('Composer, files', () => {
  it('takes pasted files as chips and photos as photos, and keeps their names out of the text', async () => {
    await mount();
    // False: the paste's own insertion (a name or a path) was prevented.
    expect(paste(pdf(), photo())).toBe(false);
    await waitFor(() => expect(chips()).toEqual(['report.pdf']));
    expect(screen.getByRole('img', { name: '相片預覽' })).toBeInTheDocument();
    expect(field()).toHaveValue('');
    expect(screen.getByRole('button', { name: '傳送' })).toBeEnabled();
  });

  it('leaves pasted words to the field', async () => {
    await mount();
    expect(fireEvent.paste(field(), { clipboardData: { files: [] } })).toBe(true);
  });

  it('leaves the words of a copied table to the field, without the picture of them', async () => {
    await mount();
    const picture = new File(['x'], 'image.png', { type: 'image/png' });
    const copied = (words: string) => ({
      clipboardData: {
        files: [picture],
        getData: (type: string) => (type === 'text/plain' ? words : ''),
      },
    });
    // True: the field's own insertion of the words goes ahead.
    expect(fireEvent.paste(field(), copied('Q3\t1,200'))).toBe(true);
    await act(async () => {});
    expect(screen.queryByRole('img', { name: '相片預覽' })).toBeNull();
    // A picture copied in a browser comes with no words, and is attached.
    expect(fireEvent.paste(field(), copied(''))).toBe(false);
    expect(await screen.findByRole('img', { name: '相片預覽' })).toBeInTheDocument();
  });

  it('reads a pasted file at once, and says when it cannot, as with a folder', async () => {
    await mount();
    const readable = pdf();
    const read = vi.spyOn(readable, 'arrayBuffer');
    const folder = new File([], 'Documents');
    folder.arrayBuffer = () => Promise.reject(new DOMException('a folder', 'NotReadableError'));
    paste(folder, readable);
    expect(read).toHaveBeenCalledTimes(1);
    expect(await screen.findByText('有 1 個項目沒有加入')).toBeInTheDocument();
    expect(screen.getByText('讀不到「Documents」，請改用拖放。')).toBeInTheDocument();
    expect(chips()).toEqual(['report.pdf']);
  });

  it('takes any file from the + menu’s picker', async () => {
    const { user } = await mount();
    const picker = document.querySelector('input[type="file"]') as HTMLInputElement;
    expect(picker).not.toHaveAttribute('accept');
    expect(picker.multiple).toBe(true);
    const opened = vi.spyOn(picker, 'click');
    await user.click(screen.getByRole('button', { name: '新增內容' }));
    await user.click(await screen.findByRole('menuitem', { name: '新增檔案或相片' }));
    expect(opened).toHaveBeenCalled();

    fireEvent.change(picker, { target: { files: [new File(['sheet'], 'q3.xlsx'), photo()] } });
    await waitFor(() => expect(chips()).toEqual(['q3.xlsx']));
    expect(screen.getByRole('img', { name: '相片預覽' })).toBeInTheDocument();
  });

  it('lets a file go before sending, back to the field', async () => {
    const { user } = await mount();
    paste(pdf('a.pdf'), pdf('b.pdf'));
    await waitFor(() => expect(chips()).toEqual(['a.pdf', 'b.pdf']));
    await user.click(screen.getByRole('button', { name: '移除「a.pdf」' }));
    expect(chips()).toEqual(['b.pdf']);
    expect(field()).toHaveFocus();
  });

  it('takes no file over 30 MB, and ten at most', async () => {
    await mount();
    paste(big('disk.iso', '', 30));
    expect(await screen.findByText('檔案超過 30 MB')).toBeInTheDocument();
    expect(chips()).toEqual([]);

    paste(...Array.from({ length: 11 }, (_, index) => pdf(`${index}.pdf`)));
    expect(await screen.findByText('一則訊息最多 10 個檔案')).toBeInTheDocument();
    expect(chips()).toHaveLength(10);
  });

  it('sends files alone, written into the account first', async () => {
    await mount();
    paste(pdf());
    await waitFor(() => expect(chips()).toEqual(['report.pdf']));
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(sends()).toEqual([
        {
          kind: 'send',
          text: withAttachments('', [written(1, 'report.pdf')]),
          images: [],
          when: 'queue',
        },
      ]),
    );
    expect(chat.fake.sent('chat.addFile')).toEqual([
      { instance: INSTANCE, name: 'report.pdf', data: btoa('pdf') },
    ]);
    expect(chips()).toEqual([]);
  });

  it('keeps the message when a file is not taken, and says so in the conversation', async () => {
    chat.failFiles();
    await mount();
    fireEvent.change(field(), { target: { value: 'read this' } });
    paste(pdf());
    await waitFor(() => expect(chips()).toEqual(['report.pdf']));
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(useChatStore.getState().chats[TAB]?.items.at(-1)).toMatchObject({
        kind: 'notice',
        code: 'file_failed',
      }),
    );
    expect(sends()).toEqual([]);
    await waitFor(() => expect(field()).toHaveValue('read this'));
    expect(chips()).toEqual(['report.pdf']);
  });

  it('keeps the message when the sandbox has no disk space left for a file', async () => {
    chat.failFiles(new DaemonError({ code: 'not_enough_disk', message: 'full' }));
    await mount();
    paste(pdf());
    await waitFor(() => expect(chips()).toEqual(['report.pdf']));
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(useChatStore.getState().chats[TAB]?.items.at(-1)).toMatchObject({
        kind: 'notice',
        code: 'disk_full',
      }),
    );
    expect(sends()).toEqual([]);
    await waitFor(() => expect(chips()).toEqual(['report.pdf']));
  });

  it('sends no more than ten files, though a failed message brought more back', async () => {
    const files = Array.from({ length: 11 }, (_, index) => ({
      id: `f${index}`,
      name: `${index}.pdf`,
      file: pdf(),
    }));
    restoreDraft(TAB, { text: '', images: [], files });
    await mount();
    expect(chips()).toHaveLength(11);
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(await screen.findByText('一則訊息最多 10 個檔案')).toBeInTheDocument();
    expect(chat.fake.sent('chat.addFile')).toEqual([]);
    expect(readDraft(TAB).files).toHaveLength(11);
  });

  it('sends a draft handed over from another tab with its files', async () => {
    const { ref } = await mount();
    const files = [{ id: 'f1', name: 'notes.txt', file: new Blob(['notes']) }];
    await act(async () => ref.current?.sendDraft({ text: 'see', images: [], files }));
    expect(sends()).toMatchObject([{ text: withAttachments('see', [written(1, 'notes.txt')]) }]);
    expect(chips()).toEqual([]);
  });

  it('waits for a dropped file still being read, and sends it along', async () => {
    const dropped = await mountForSlowDrop();
    fireEvent.change(field(), { target: { value: 'look' } });
    dropped.drop('log.txt');
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(screen.getByRole('button', { name: '傳送' })).toBeDisabled();
    expect(sends()).toEqual([]);

    await dropped.arrive(new Blob(['log']));
    await waitFor(() =>
      expect(sends()).toMatchObject([{ text: withAttachments('look', [written(1, 'log.txt')]) }]),
    );
    expect(field()).toHaveValue('');
  });

  /** A message with a file that goes up only once the test says how that went. */
  async function sendSlowFile() {
    let finish = () => {};
    let fail = () => {};
    chat.fake.answer(
      'chat.addFile',
      () =>
        new Promise((resolve, reject) => {
          finish = () => resolve({ id: 'file-1', path: written(1, 'report.pdf') });
          fail = () => reject(new Error('no room'));
        }),
    );
    await mount();
    paste(pdf());
    await waitFor(() => expect(chips()).toEqual(['report.pdf']));
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() => expect(chat.fake.sent('chat.addFile')).toHaveLength(1));
    return { finish: () => act(async () => finish()), fail: () => act(async () => fail()) };
  }

  it('sends what was typed next once the message before has gone up, and once only', async () => {
    const slow = await sendSlowFile();
    // With nothing in the box yet, Enter asks for nothing.
    fireEvent.keyDown(field(), { key: 'Enter' });
    fireEvent.change(field(), { target: { value: 'and then this' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(sends()).toEqual([]);

    await slow.finish();
    await waitFor(() => expect(sends()).toHaveLength(2));
    await act(async () => {});
    expect(sends()).toMatchObject([
      { text: withAttachments('', [written(1, 'report.pdf')]) },
      { text: 'and then this' },
    ]);
    expect(field()).toHaveValue('');
  });

  it('does not send words typed after an Enter that had nothing to send', async () => {
    const slow = await sendSlowFile();
    fireEvent.keyDown(field(), { key: 'Enter' });
    fireEvent.change(field(), { target: { value: 'half a thou' } });
    await slow.finish();
    await waitFor(() => expect(sends()).toHaveLength(1));
    await act(async () => {});
    expect(sends()).toHaveLength(1);
    expect(field()).toHaveValue('half a thou');
  });

  it.each(['', 'never mind, and al'])(
    'sends nothing more when the box was changed to “%s” after that Enter',
    async (since) => {
      const slow = await sendSlowFile();
      fireEvent.change(field(), { target: { value: 'never mind' } });
      fireEvent.keyDown(field(), { key: 'Enter', metaKey: true });
      fireEvent.change(field(), { target: { value: since } });
      await slow.finish();
      await waitFor(() => expect(sends()).toHaveLength(1));
      await act(async () => {});
      expect(sends()).toHaveLength(1);
      expect(chat.sent('stop')).toEqual([]);
      expect(field()).toHaveValue(since);
    },
  );

  it('keeps both in the box when the message before could not go', async () => {
    const slow = await sendSlowFile();
    fireEvent.change(field(), { target: { value: 'and then this' } });
    fireEvent.keyDown(field(), { key: 'Enter' });
    await slow.fail();
    await waitFor(() => expect(chips()).toEqual(['report.pdf']));
    await act(async () => {});
    expect(field()).toHaveValue('and then this');
    expect(sends()).toEqual([]);
  });

  it('does not send when a dropped file Enter waited for cannot be read', async () => {
    const dropped = await mountForSlowDrop();
    fireEvent.change(field(), { target: { value: 'look' } });
    dropped.drop('log.txt');
    fireEvent.keyDown(field(), { key: 'Enter' });

    await dropped.fail(new DaemonError({ code: 'not_found', message: 'gone' }));
    expect(await screen.findByText('讀不到「log.txt」，請再拖放一次。')).toBeInTheDocument();
    expect(sends()).toEqual([]);
    expect(field()).toHaveValue('look');
    expect(screen.getByRole('button', { name: '傳送' })).toBeEnabled();
  });

  it('keeps the draft when a pasted file turns out unreadable, until Enter again', async () => {
    const late = slowUnreadable('late.pdf');
    await mount();
    fireEvent.change(field(), { target: { value: 'read these' } });
    // The one that fails came first, in a paste of its own.
    paste(late.file);
    paste(pdf());
    fireEvent.keyDown(field(), { key: 'Enter' });

    await late.fail();
    expect(await screen.findByText('讀不到「late.pdf」，請改用拖放。')).toBeInTheDocument();
    await waitFor(() => expect(chips()).toEqual(['report.pdf']));
    expect(sends()).toEqual([]);
    expect(chat.fake.sent('chat.addFile')).toEqual([]);
    expect(field()).toHaveValue('read these');
    expect(field()).toHaveFocus();

    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(sends()).toMatchObject([
        { text: withAttachments('read these', [written(1, 'report.pdf')]) },
      ]),
    );
  });

  it.each([
    ['a file too large', () => [big('disk.iso', '', 30)], '檔案超過 30 MB'],
    ['a photo too large', () => [big('x.png', 'image/png', 8)], '相片超過 8 MB'],
    [
      'a file too many',
      () => Array.from({ length: 11 }, (_, index) => pdf(`${index}.pdf`)),
      '一則訊息最多 10 個檔案',
    ],
    ['a photo too many', () => Array.from({ length: 6 }, photo), '一則訊息最多 5 張相片'],
  ])('does not send when Enter waited and there was %s', async (_case, files, notice) => {
    await mount();
    fireEvent.change(field(), { target: { value: 'see' } });
    paste(...files());
    fireEvent.keyDown(field(), { key: 'Enter' });
    expect(await screen.findByText(notice)).toBeInTheDocument();
    await waitFor(() => expect(screen.getByRole('button', { name: '傳送' })).toBeEnabled());
    expect(sends()).toEqual([]);
    expect(field()).toHaveValue('see');
  });

  it('sends when what was not added had been said before Enter', async () => {
    const dropped = await mountForSlowDrop();
    const folder = new File([], 'Documents');
    folder.arrayBuffer = () => Promise.reject(new DOMException('a folder', 'NotReadableError'));
    paste(folder);
    expect(await screen.findByText('有 1 個項目沒有加入')).toBeInTheDocument();
    dropped.drop('log.txt');
    fireEvent.keyDown(field(), { key: 'Enter' });

    await dropped.arrive(new Blob(['log']));
    await waitFor(() =>
      expect(sends()).toMatchObject([{ text: withAttachments('', [written(1, 'log.txt')]) }]),
    );
  });
});
