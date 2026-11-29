import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DroppedFile, FileDropEvent } from '@/ipc/client';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type { InstanceId } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountSettingsSheet } from '../AccountSettingsSheet';
import { base64Of } from './pictureFile';

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 1, 2]);

function picture(name = 'cat.png', type = 'image/png', bytes = PNG, size?: number): File {
  const file = new File([bytes.slice()], name, { type });
  if (size !== undefined) Object.defineProperty(file, 'size', { value: size });
  return file;
}

const listeners = new Set<(event: FileDropEvent) => void>();
const emit = (event: FileDropEvent) =>
  act(() => {
    for (const listener of listeners) listener(event);
  });

async function mount(instanceId: InstanceId = ids.work) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const readDroppedImage = vi.fn(
    async (_path: string, _purpose?: string): Promise<Blob> => new Blob([PNG.slice()]),
  );
  Object.assign(connection.host, {
    onFileDrop(listener: (event: FileDropEvent) => void) {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    readDroppedImage,
  });
  const answer = connection.client.call.bind(connection.client);
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(
    <AccountSettingsSheet isOpen onOpenChange={vi.fn()} instanceId={instanceId} />,
    { connection },
  );
  await screen.findByRole('tabpanel', { name: '一般' });
  const fileInput = () => {
    const input = document.querySelector<HTMLInputElement>('input[type="file"]');
    if (!input) throw new Error('no file input');
    return input;
  };
  const setAvatarCalls = () =>
    call.mock.calls.filter(([method]) => method === 'instance.setAvatar');
  return { ...rendered, answer, call, readDroppedImage, fileInput, setAvatarCalls };
}

/** The crop sheet's picture finishes loading at its natural size. */
async function loadIn(width: number, height: number) {
  const sheet = await screen.findByRole('dialog', { name: '調整頭像' });
  const image = sheet.querySelector('img');
  if (!image) throw new Error('no picture');
  Object.defineProperty(image, 'naturalWidth', { value: width });
  Object.defineProperty(image, 'naturalHeight', { value: height });
  fireEvent.load(image);
  return sheet;
}

beforeEach(() => {
  listeners.clear();
  URL.createObjectURL = vi.fn(() => 'blob:picture');
  URL.revokeObjectURL = vi.fn();
});

afterEach(() => vi.clearAllMocks());

describe('the account picture in 一般', () => {
  it('shows the initial and offers a picture for an account without one', async () => {
    const { unmount } = await mount(ids.work);
    const well = screen.getByRole('button', { name: '更換 Work 的頭像' });
    expect(within(well).getByText('W')).toBeInTheDocument();
    expect(well.querySelector('img')).toBeNull();
    expect(screen.getByRole('button', { name: '選擇圖片…' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '移除頭像' })).toBeNull();
    expect(screen.getByText('也可以把圖片拖進來或直接貼上')).toBeInTheDocument();
    unmount();
  });

  it('shows the picture of an account that has one, with 移除', async () => {
    const { unmount } = await mount(ids.personal);
    const well = screen.getByRole('button', { name: '更換 Personal 的頭像' });
    const image = await waitFor(() => {
      const found = well.querySelector('img');
      if (!found) throw new Error('not read yet');
      return found;
    });
    expect(image).toHaveAttribute('src', expect.stringMatching(/^data:image\//));
    expect(image).toHaveAttribute('alt', '');
    fireEvent.load(image);
    expect(image.parentElement).toHaveAttribute('data-picture', 'true');
    expect(within(well).queryByText('P')).toBeNull();
    expect(screen.getByRole('button', { name: '移除頭像' })).toHaveTextContent('移除');
    unmount();
  });

  it('frames a chosen picture and sends the file as it was, with the square in its pixels', async () => {
    const { user, fileInput, call, unmount } = await mount(ids.work);
    await user.upload(fileInput(), picture());
    const sheet = await loadIn(800, 600);
    // A rounded square, like the account's avatar, not the person's circle.
    expect(sheet.querySelector('[data-shape="roundedSquare"]')).not.toBeNull();
    await user.click(within(sheet).getByRole('button', { name: '儲存' }));
    await waitFor(() => expect(screen.queryByRole('dialog', { name: '調整頭像' })).toBeNull());
    expect(call).toHaveBeenCalledWith('instance.setAvatar', {
      instance: ids.work,
      image: base64Of(PNG),
      crop: { x: 100, y: 0, size: 600 },
    });

    // Kept: the version moved on, so 移除 shows; removing it goes back to the initial.
    const remove = await screen.findByRole('button', { name: '移除頭像' });
    await user.click(remove);
    await waitFor(() => expect(screen.queryByRole('button', { name: '移除頭像' })).toBeNull());
    expect(call).toHaveBeenCalledWith('instance.clearAvatar', { instance: ids.work });
    expect(screen.getByRole('button', { name: '更換 Work 的頭像' })).toHaveFocus();
    unmount();
  });

  it('sends the square zoomed into, and keeps the sheet open with the reason on failure', async () => {
    const { user, fileInput, answer, call, unmount } = await mount(ids.work);
    call.mockImplementation((method, params) => {
      if (method === 'instance.setAvatar') {
        return Promise.reject(new DaemonError(apiError('avatar_invalid', 'unreadable')));
      }
      return answer(method, params);
    });
    await user.upload(fileInput(), picture());
    const sheet = await loadIn(800, 600);
    await user.click(within(sheet).getByRole('button', { name: '放大' }));
    await user.click(within(sheet).getByRole('button', { name: '儲存' }));
    expect(await within(sheet).findByText('無法使用這張圖片')).toBeInTheDocument();
    expect(
      within(sheet).getByText('請改用 10 MB 以內的 PNG、JPEG、WebP、GIF 或 HEIC 圖片。'),
    ).toBeInTheDocument();
    expect(call).toHaveBeenCalledWith('instance.setAvatar', {
      instance: ids.work,
      image: base64Of(PNG),
      // At 120%, 500 of the 600 pixels show, still centered.
      crop: { x: 150, y: 50, size: 500 },
    });
    unmount();
  });

  it('refuses a file that is too large or not a picture, before showing it', async () => {
    const { fileInput, setAvatarCalls, unmount } = await mount(ids.work);
    fireEvent.change(fileInput(), {
      target: { files: [picture('huge.png', 'image/png', PNG, 10 * 1024 * 1024 + 1)] },
    });
    expect(await screen.findByText('無法使用這張圖片')).toBeInTheDocument();
    expect(
      screen.getByText('請改用 10 MB 以內的 PNG、JPEG、WebP、GIF 或 HEIC 圖片。'),
    ).toBeInTheDocument();
    // Named like a picture, but its bytes say otherwise.
    fireEvent.change(fileInput(), {
      target: { files: [picture('cat.gif', 'image/gif', new TextEncoder().encode('hello'))] },
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByRole('dialog', { name: '調整頭像' })).toBeNull();
    expect(setAvatarCalls()).toEqual([]);
    unmount();
  });

  it('takes a picture dropped from the browser, lighting the well while it hovers', async () => {
    const { unmount } = await mount(ids.work);
    const well = screen.getByRole('button', { name: '更換 Work 的頭像' });
    await emit({ phase: 'enter', position: { x: 400, y: 400 } });
    expect(well).toHaveAttribute('data-armed', 'true');
    expect(well).not.toHaveAttribute('data-over');
    expect(screen.getByText('放開即可設為頭像')).toBeInTheDocument();
    // jsdom lays nothing out: the well is the point at the top left.
    await emit({ phase: 'over', position: { x: 2, y: 3 } });
    expect(well).toHaveAttribute('data-over', 'true');

    const dropped: DroppedFile = { path: null, file: picture(), name: 'cat.png' };
    await emit({ phase: 'drop', files: [dropped], position: { x: 2, y: 3 } });
    expect(well).not.toHaveAttribute('data-armed');
    expect(await screen.findByRole('dialog', { name: '調整頭像' })).toBeInTheDocument();

    // The crop sheet is in front now: another drop is not the well's.
    await emit({ phase: 'enter', position: { x: 2, y: 3 } });
    expect(well).not.toHaveAttribute('data-armed');
    unmount();
  });

  it('reads a picture the desktop shell dropped by its path', async () => {
    const { readDroppedImage, unmount } = await mount(ids.work);
    await emit({ phase: 'enter' });
    await emit({
      phase: 'drop',
      files: [
        { path: '/Users/me/notes.txt', file: null, name: 'notes.txt' },
        { path: '/Users/me/Desktop/cat.png', file: null, name: 'cat.png' },
      ],
    });
    expect(await screen.findByRole('dialog', { name: '調整頭像' })).toBeInTheDocument();
    // Read no larger than an avatar may be.
    expect(readDroppedImage).toHaveBeenCalledExactlyOnceWith('/Users/me/Desktop/cat.png', 'avatar');
    unmount();
  });

  it('explains a dropped file the desktop shell would not read', async () => {
    const { readDroppedImage, unmount } = await mount(ids.work);
    readDroppedImage.mockRejectedValueOnce({
      code: 'avatar_invalid',
      message: 'not a picture',
      params: { field: 'image' },
    });
    await emit({ phase: 'enter' });
    await emit({
      phase: 'drop',
      files: [{ path: '/Users/me/scan.png', file: null, name: 'scan.png' }],
    });
    expect(await screen.findByText('無法使用這張圖片')).toBeInTheDocument();
    expect(screen.queryByRole('dialog', { name: '調整頭像' })).toBeNull();

    // Moved or deleted since it was dropped: said by its name.
    readDroppedImage.mockRejectedValueOnce({ code: 'not_found', message: 'gone' });
    await emit({ phase: 'enter' });
    await emit({
      phase: 'drop',
      files: [{ path: '/Users/me/old.png', file: null, name: 'old.png' }],
    });
    expect(await screen.findByText('找不到「old.png」')).toBeInTheDocument();
    unmount();
  });

  it('takes a pasted picture, but leaves a paste into a text field alone', async () => {
    const { unmount } = await mount(ids.work);
    fireEvent.paste(screen.getByRole('textbox', { name: '名稱' }), {
      clipboardData: { files: [picture()] },
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.queryByRole('dialog', { name: '調整頭像' })).toBeNull();

    const well = screen.getByRole('button', { name: '更換 Work 的頭像' });
    well.focus();
    fireEvent.paste(well, { clipboardData: { files: [picture('Pasted.png')] } });
    expect(await screen.findByRole('dialog', { name: '調整頭像' })).toBeInTheDocument();
    unmount();
  });
});
