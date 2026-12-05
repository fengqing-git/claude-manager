import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DroppedFile, FileDropEvent } from '@/ipc/client';
import { DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { Composer } from './Composer';
import { showChat } from './chatTestKit';
import { forgetDraft, readDraft } from './draft/draftStore';

vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));
vi.mock('./chatActions', () => ({
  stopTurn: vi.fn(),
  refreshUsage: vi.fn(),
  refreshContext: vi.fn(),
  showChatPane: vi.fn(),
}));
vi.mock('./modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));

const TAB = 'tab';
// The mock's account "Work" (slot 1) shares this folder.
const FOLDER = '/Users/me/Developer/app';

const atPath = (path: string): DroppedFile => ({
  path,
  file: null,
  name: path.slice(path.lastIndexOf('/') + 1),
});
const photo = (): DroppedFile => ({
  path: null,
  file: new File(['x'], 'shot.png', { type: 'image/png' }),
  name: 'shot.png',
});

/** What the app reads at a dropped path: a PNG's first bytes for a picture, words for the rest. */
const bytesAt = async (path: string) =>
  new Blob([path.endsWith('.png') ? new Uint8Array([0x89, 0x50, 0x4e, 0x47]) : `at ${path}`]);
const readDroppedFile = vi.fn(bytesAt);

/** The next reads wait until the test hands over what each got. */
function slowReads() {
  const waiting = new Map<string, (bytes: Blob) => void>();
  readDroppedFile.mockImplementation(
    (path) => new Promise<Blob>((resolve) => waiting.set(path, resolve)),
  );
  return (path: string) => act(async () => waiting.get(path)?.(await bytesAt(path)));
}

const refusal = (code: 'invalid_request' | 'not_found', reason?: string) =>
  new DaemonError({ code, message: 'refused', ...(reason ? { params: { reason } } : {}) });

const listeners = new Set<(event: FileDropEvent) => void>();
const emit = (event: FileDropEvent) =>
  act(() => {
    for (const listener of listeners) listener(event);
  });
const drop = async (files: readonly DroppedFile[]) => {
  await emit({ phase: 'enter' });
  await emit({ phase: 'drop', files });
};

async function mount() {
  const connection = createMockConnection({ live: false, latency: 0 });
  Object.assign(connection.host, {
    onFileDrop(listener: (event: FileDropEvent) => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    readDroppedFile,
  });
  const rendered = renderWithProviders(<Composer tabId={TAB} />, { connection });
  await screen.findByRole('textbox');
  // What is shared with the account is known before anything is dropped.
  await waitFor(() => {
    expect(rendered.queryClient.getQueryData(queryKeys.folders)).toBeDefined();
    expect(rendered.queryClient.getQueryData(queryKeys.instances)).toBeDefined();
  });
  return rendered;
}

const field = () => screen.getByRole('textbox') as HTMLTextAreaElement;
const box = () => field().closest('[data-field-row]') as HTMLElement;
const chips = () =>
  within(screen.getByRole('list', { name: '已加入的檔案' }))
    .getAllByRole('listitem')
    .map((chip) => chip.textContent);
const names = () => readDraft(TAB).files.map((file) => file.name);

describe('Composer, files dropped on the window', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    readDroppedFile.mockReset().mockImplementation(bytesAt);
    listeners.clear();
    toastQueue.clear();
    URL.createObjectURL = vi.fn(() => 'blob:preview');
    URL.revokeObjectURL = vi.fn();
    useTerminalStore.setState((state) => ({
      tabs: {
        ...state.tabs,
        [TAB]: {
          id: TAB,
          slot: 1,
          kind: 'claude',
          cwd: FOLDER,
          chat: true,
          title: 'app',
          phase: 'ready',
          exitCode: null,
          endedByStop: false,
          error: null,
        },
      },
    }));
    showChat(TAB, { cli: '2.1.325', model: 'claude-opus-5-5', effort: 'high' });
    forgetDraft(TAB);
  });

  afterEach(() => {
    delete (Element.prototype as Partial<Element>).checkVisibility;
    for (const element of document.querySelectorAll('[data-test-dialog]')) element.remove();
  });

  it('outlines the box and says what a drop does while files hover', async () => {
    await mount();
    expect(box()).not.toHaveAttribute('data-drop');
    await emit({ phase: 'enter' });
    expect(box()).toHaveAttribute('data-drop');
    expect(field()).toHaveAttribute('placeholder', '放開以加入');
    await emit({ phase: 'leave' });
    expect(box()).not.toHaveAttribute('data-drop');
    expect(field()).toHaveAttribute('placeholder', '想做什麼都可以');
  });

  it('keeps the hint in sight over what is already written', async () => {
    await mount();
    fireEvent.change(field(), { target: { value: 'half a thought' } });
    await emit({ phase: 'enter' });
    expect(box()).toHaveTextContent('放開以加入');
  });

  it('attaches a dropped photo, as paste does', async () => {
    await mount();
    await drop([photo()]);
    expect(await screen.findByRole('img')).toHaveAttribute('src', 'blob:preview');
    expect(readDraft(TAB).images).toHaveLength(1);
    expect(box()).not.toHaveAttribute('data-drop');
  });

  it('copies files of a shared folder in as chips, typing nothing', async () => {
    await mount();
    fireEvent.change(field(), { target: { value: 'look at' } });
    field().blur();
    await drop([atPath(`${FOLDER}/src/订单列表.xlsx`), atPath(`${FOLDER}/docs/setup.md`)]);
    await waitFor(() => expect(chips()).toEqual(['订单列表.xlsx', 'setup.md']));
    expect(readDroppedFile.mock.calls).toEqual([
      [`${FOLDER}/src/订单列表.xlsx`],
      [`${FOLDER}/docs/setup.md`],
    ]);
    expect(readDraft(TAB).files[0]?.file.size).toBeGreaterThan(0);
    // The box takes the words about them next, as after a paste.
    expect(field()).toHaveValue('look at');
    expect(field()).toHaveFocus();
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('types a shared folder at the caret instead, relative to the session’s folder', async () => {
    readDroppedFile.mockRejectedValue(refusal('invalid_request', 'folder'));
    await mount();
    fireEvent.change(field(), { target: { value: 'look at' } });
    await drop([atPath(`${FOLDER}/src`), atPath(`${FOLDER}/docs`)]);
    await waitFor(() => expect(field()).toHaveValue('look at @src @docs '));
    expect(field().selectionStart).toBe(field().value.length);
    expect(readDraft(TAB)).toMatchObject({ images: [], files: [] });
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('quotes a shared folder the CLI would otherwise cut short', async () => {
    readDroppedFile.mockRejectedValue(refusal('invalid_request', 'folder'));
    await mount();
    fireEvent.change(field(), { target: { value: '看看，' } });
    await drop([atPath(`${FOLDER}/My Notes`), atPath(`${FOLDER}/docs/报告`)]);
    // A space ahead: the CLI reads no `@` right after a full-width comma.
    await waitFor(() => expect(field()).toHaveValue('看看， @"My Notes" @"docs/报告" '));
  });

  it('types shared folders in the order they were dropped, though told in another', async () => {
    const answers = new Map<string, () => void>();
    readDroppedFile.mockImplementation(
      (path) =>
        new Promise<Blob>((_, reject) =>
          answers.set(path, () => reject(refusal('invalid_request', 'folder'))),
        ),
    );
    await mount();
    await drop([atPath(`${FOLDER}/a`)]);
    await drop([atPath(`${FOLDER}/b`)]);
    await act(async () => {
      answers.get(`${FOLDER}/b`)?.();
      answers.get(`${FOLDER}/a`)?.();
    });
    await waitFor(() => expect(field()).toHaveValue('@a @b '));
  });

  it('attaches a shared photo as a thumbnail', async () => {
    await mount();
    await drop([atPath(`${FOLDER}/art/shot.png`)]);
    expect(await screen.findByRole('img')).toHaveAttribute('src', 'blob:preview');
    expect(readDroppedFile.mock.calls).toEqual([[`${FOLDER}/art/shot.png`]]);
    expect(readDraft(TAB).images[0]?.file.type).toBe('image/png');
    expect(names()).toEqual([]);
  });

  it('attaches what is outside the shared folders, a picture as a photo and the rest as files', async () => {
    await mount();
    await drop([
      atPath('/Users/me/Desktop/report.pdf'),
      atPath('/Users/me/Desktop/shot.png'),
      atPath(`${FOLDER}/src/auth.rs`),
    ]);
    expect(await screen.findByRole('img')).toHaveAttribute('src', 'blob:preview');
    expect(chips()).toEqual(['report.pdf', 'auth.rs']);
    expect(field()).toHaveValue('');
    // Read at once: the app only reads the latest drop's paths.
    expect(readDroppedFile.mock.calls).toEqual([
      ['/Users/me/Desktop/report.pdf'],
      ['/Users/me/Desktop/shot.png'],
      [`${FOLDER}/src/auth.rs`],
    ]);
    expect(readDraft(TAB).images[0]?.file.type).toBe('image/png');
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('attaches a shared file whose path @ cannot carry', async () => {
    await mount();
    await drop([atPath(`${FOLDER}/C#/todo.md`)]);
    await waitFor(() => expect(names()).toEqual(['todo.md']));
    expect(field()).toHaveValue('');
  });

  it('attaches a file with no path, as the browser preview hands over', async () => {
    await mount();
    const notes = new File(['x'], 'notes.txt', { type: 'text/plain' });
    await drop([{ path: null, file: notes, name: 'notes.txt' }]);
    await waitFor(() => expect(names()).toEqual(['notes.txt']));
    expect(readDroppedFile).not.toHaveBeenCalled();
  });

  it.each([
    [
      'a folder',
      atPath('/Users/me/Documents'),
      refusal('invalid_request', 'folder'),
      '「Documents」是資料夾，沒辦法附加。先和「Work」共用它，再拖進來一次。',
    ],
    [
      'a shared folder whose path @ cannot carry',
      atPath(`${FOLDER}/C#`),
      refusal('invalid_request', 'folder'),
      '「C#」的路徑含有 # 或 "，沒辦法用 @ 帶入。',
    ],
    [
      'a file over 30 MB',
      atPath('/Users/me/Movies/talk.mov'),
      refusal('invalid_request', 'tooLarge'),
      '「talk.mov」超過 30 MB。',
    ],
    [
      'a file reached through a link',
      atPath('/Users/me/Desktop/build.log'),
      refusal('invalid_request', 'link'),
      '「build.log」的路徑經過符號連結，為了安全沒有讀取。請拖入原始檔案。',
    ],
    [
      'a file it could not read',
      atPath('/Users/me/Desktop/gone.txt'),
      refusal('not_found'),
      '讀不到「gone.txt」，請再拖放一次。',
    ],
  ])('says why it did not attach %s', async (_case, dropped, error, reason) => {
    readDroppedFile.mockRejectedValue(error);
    await mount();
    await drop([dropped]);
    expect(await screen.findByText('有 1 個項目沒有加入')).toBeInTheDocument();
    expect(screen.getByText(reason)).toBeInTheDocument();
    expect(field()).toHaveValue('');
    expect(readDraft(TAB)).toMatchObject({ images: [], files: [] });
  });

  it('explains what it could not add in one notice, and adds the rest', async () => {
    readDroppedFile.mockImplementation(async (path) => {
      if (path.endsWith('.txt')) return bytesAt(path);
      throw refusal('invalid_request', 'folder');
    });
    await mount();
    await drop([
      atPath('/Users/me/Documents'),
      atPath('/Users/me/Desktop/notes.txt'),
      atPath('/Users/me/Pictures'),
    ]);
    expect(await screen.findByText('有 2 個項目沒有加入')).toBeInTheDocument();
    expect(
      screen.getByText('「Documents」是資料夾，沒辦法附加。先和「Work」共用它，再拖進來一次。'),
    ).toBeInTheDocument();
    expect(names()).toEqual(['notes.txt']);
    expect(toastQueue.visibleToasts).toHaveLength(1);
  });

  it('keeps the drop’s order, a quick drop after a slow one too', async () => {
    const arrive = slowReads();
    await mount();
    await drop([atPath('/Users/me/Desktop/a.txt'), atPath('/Users/me/Desktop/b.txt')]);
    await drop([{ path: null, file: new File(['x'], 'c.txt'), name: 'c.txt' }]);
    await arrive('/Users/me/Desktop/b.txt');
    expect(names()).toEqual([]);
    await arrive('/Users/me/Desktop/a.txt');
    await waitFor(() => expect(names()).toEqual(['a.txt', 'b.txt', 'c.txt']));
    expect(chips()).toEqual(['a.txt', 'b.txt', 'c.txt']);
  });

  it('puts what was read in the box it was dropped on, though another view shows by then', async () => {
    const arrive = slowReads();
    const { unmount } = await mount();
    await drop([atPath('/Users/me/Desktop/a.txt')]);
    unmount();
    await arrive('/Users/me/Desktop/a.txt');
    await waitFor(() => expect(names()).toEqual(['a.txt']));
  });

  it('says so when the tab closed before its files were read', async () => {
    const arrive = slowReads();
    const { unmount } = await mount();
    await drop([atPath('/Users/me/Desktop/a.txt')]);
    unmount();
    useTerminalStore.setState((state) => {
      const { [TAB]: _closed, ...tabs } = state.tabs;
      return { tabs };
    });
    await arrive('/Users/me/Desktop/a.txt');
    await waitFor(() => expect(toastQueue.visibleToasts).toHaveLength(1));
    expect(toastQueue.visibleToasts[0]?.content.title).toBe('有 1 個項目沒有加入');
    expect(names()).toEqual([]);
  });

  it('takes twenty items at most, and says so', async () => {
    readDroppedFile.mockRejectedValue(refusal('invalid_request', 'folder'));
    await mount();
    await drop(Array.from({ length: 21 }, (_, index) => atPath(`${FOLDER}/d${index}`)));
    expect(await screen.findByText('一次最多加入 20 個項目，其餘的沒有加入。')).toBeInTheDocument();
    await waitFor(() => expect(field().value.match(/@d\d+/g)).toHaveLength(20));
  });

  it('leaves a drop alone while a dialog is open', async () => {
    await mount();
    const dialog = document.createElement('div');
    dialog.setAttribute('aria-modal', 'true');
    dialog.dataset.testDialog = '';
    document.body.append(dialog);
    await drop([atPath(`${FOLDER}/src/auth.rs`), photo()]);
    expect(box()).not.toHaveAttribute('data-drop');
    expect(field()).toHaveValue('');
    expect(readDroppedFile).not.toHaveBeenCalled();
    expect(screen.queryByRole('img')).toBeNull();
  });

  it('leaves a drop alone while the box is not on screen', async () => {
    await mount();
    Element.prototype.checkVisibility = () => false;
    await drop([atPath(`${FOLDER}/src/auth.rs`)]);
    expect(box()).not.toHaveAttribute('data-drop');
    expect(field()).toHaveValue('');
    expect(readDroppedFile).not.toHaveBeenCalled();
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });
});
