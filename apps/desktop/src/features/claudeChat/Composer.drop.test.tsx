import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DroppedFile, FileDropEvent } from '@/ipc/client';
import { createMockConnection } from '@/ipc/mock';
import { queryKeys } from '@/ipc/queryKeys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { Composer } from './Composer';
import { useChatStore } from './chatStore';
import { forgetDraft, readDraft } from './draft/draftStore';

vi.mock('@/ui/LiveRegion', () => ({ announce: vi.fn() }));
vi.mock('./bridgeSession', () => ({
  fillPrompt: vi.fn(async () => 'filled'),
  uploadImage: vi.fn(async () => '/cache/x.png'),
  noteHandover: vi.fn(),
  stopTurn: vi.fn(),
  chooseModel: vi.fn(),
  refreshUsage: vi.fn(),
  refreshContext: vi.fn(),
  showChatPane: vi.fn(),
  tabFolder: vi.fn(() => null),
  requestAnswer: vi.fn(async () => null),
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

describe('Composer, files dropped on the window', () => {
  beforeEach(() => {
    vi.clearAllMocks();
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
    useChatStore.getState().begin(TAB);
    useChatStore.getState().activate(TAB, '2.1.325', 'claude-opus-5-5', 'high');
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

  it('mentions files of a shared folder at the caret, relative to the session’s folder', async () => {
    await mount();
    fireEvent.change(field(), { target: { value: 'look at' } });
    await drop([atPath(`${FOLDER}/src/auth.rs`), atPath(`${FOLDER}/docs/setup.md`)]);
    expect(field()).toHaveValue('look at @src/auth.rs @docs/setup.md ');
    expect(field().selectionStart).toBe(field().value.length);
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });

  it('explains what it could not add in one notice, with the first item’s reason', async () => {
    await mount();
    await drop([
      atPath('/Users/me/Desktop/notes.txt'),
      atPath('/Users/me/Desktop/shot.png'),
      atPath(`${FOLDER}/src/auth.rs`),
    ]);
    expect(field()).toHaveValue('@src/auth.rs ');
    expect(await screen.findByText('有 2 個項目沒有加入')).toBeInTheDocument();
    expect(
      screen.getByText(
        '「notes.txt」不在「Work」的共用資料夾裡。先和這個帳號共用它所在的資料夾，就能用 @ 帶入。',
      ),
    ).toBeInTheDocument();
    expect(toastQueue.visibleToasts).toHaveLength(1);
  });

  it.each([
    [
      'an image outside the shared folders',
      atPath('/Users/me/Desktop/shot.png'),
      '「shot.png」不在共用資料夾裡，從這裡讀不到。請複製圖片後貼上，或按「＋」新增相片。',
    ],
    [
      'a path with a space',
      atPath(`${FOLDER}/My Notes/todo.md`),
      '「todo.md」的路徑含有空白，沒辦法用 @ 帶入。',
    ],
    [
      'a file with no path, as the browser preview hands over',
      { path: null, file: new File(['x'], 'notes.txt', { type: 'text/plain' }), name: 'notes.txt' },
      '瀏覽器預覽拿不到檔案的位置，只能加入圖片。',
    ],
  ])('says why it refused %s', async (_case, dropped, reason) => {
    await mount();
    await drop([dropped]);
    expect(await screen.findByText('有 1 個項目沒有加入')).toBeInTheDocument();
    expect(screen.getByText(reason)).toBeInTheDocument();
    expect(field()).toHaveValue('');
  });

  it('takes twenty items at most, and says so', async () => {
    await mount();
    await drop(Array.from({ length: 21 }, (_, index) => atPath(`${FOLDER}/f${index}.rs`)));
    expect(await screen.findByText('一次最多加入 20 個項目，其餘的沒有加入。')).toBeInTheDocument();
    expect(field().value.match(/@f\d+\.rs/g)).toHaveLength(20);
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
    expect(screen.queryByRole('img')).toBeNull();
  });

  it('leaves a drop alone while the box is not on screen', async () => {
    await mount();
    Element.prototype.checkVisibility = () => false;
    await drop([atPath(`${FOLDER}/src/auth.rs`)]);
    expect(box()).not.toHaveAttribute('data-drop');
    expect(field()).toHaveValue('');
    expect(toastQueue.visibleToasts).toHaveLength(0);
  });
});
