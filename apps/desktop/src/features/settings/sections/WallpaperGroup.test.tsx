import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { setUiPreferences } from '@/app/uiPreferences';
import { base64Of } from '@/features/accounts/avatar/pictureFile';
import type { FileDropEvent } from '@/ipc/client';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { WallpaperGroup } from './WallpaperGroup';

vi.mock('@/features/wallpaper/picture', () => ({
  loadPicture: vi.fn(async () => ({
    version: '0123456789abcdef',
    url: 'blob:wallpaper/1',
    width: 2560,
    height: 1440,
    tones: { brightest: [255, 255, 255], darkest: [0, 0, 0] },
  })),
}));

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 7, 9]);
const RULES = '請改用 50 MB 以內的 PNG、JPEG、WebP、GIF 或 HEIC 圖片。';

function picture(name = 'sakura.png', bytes = PNG, size?: number): File {
  const file = new File([bytes.slice()], name, { type: 'image/png' });
  if (size !== undefined) Object.defineProperty(file, 'size', { value: size });
  return file;
}

/** The chunks sent for the wallpaper, as base64. */
function sent(call: { mock: { calls: unknown[][] } }): string[] {
  return call.mock.calls
    .filter(([method]) => method === 'wallpaper.uploadChunk')
    .map(([, params]) => (params as { data: string }).data);
}

const listeners = new Set<(event: FileDropEvent) => void>();
const emit = (event: FileDropEvent) =>
  act(() => {
    for (const listener of listeners) listener(event);
  });

async function mount() {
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
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(<WallpaperGroup />, { connection });
  await screen.findByRole('button', { name: '選擇桌布圖片' });
  const fileInput = () => {
    const input = document.querySelector<HTMLInputElement>('input[type="file"]');
    if (!input) throw new Error('no file input');
    return input;
  };
  const calls = (method: string) => call.mock.calls.filter(([name]) => name === method);
  return { ...rendered, call, calls, fileInput, readDroppedImage };
}

beforeEach(() => listeners.clear());

afterEach(() => {
  setUiPreferences({ reduceTransparency: false });
  vi.clearAllMocks();
});

describe('「桌布」 in 外觀', () => {
  it('offers a picture, and nothing to tune, before there is one', async () => {
    const { unmount } = await mount();
    expect(screen.getByRole('heading', { name: '桌布' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '選擇圖片…' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '移除桌布' })).toBeNull();
    expect(screen.queryByRole('slider')).toBeNull();
    expect(screen.queryByRole('radiogroup', { name: '顯示方式' })).toBeNull();
    expect(screen.getByText(/圖片只存在這台電腦/)).toBeInTheDocument();
    unmount();
  });

  it('keeps a chosen picture at once, then tunes and removes it', async () => {
    const { user, fileInput, call, calls, unmount } = await mount();
    await user.upload(fileInput(), picture());
    await waitFor(() => expect(calls('wallpaper.set')).toHaveLength(1));
    expect(sent(call)).toEqual([base64Of(PNG)]);

    const dim = await screen.findByRole('slider', { name: '暗度' });
    expect(dim).toHaveAttribute('aria-valuetext', '30%');
    expect(screen.getByRole('slider', { name: '模糊' })).toHaveValue('20');
    expect(screen.getByText('20 px')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '更換圖片…' })).toBeInTheDocument();
    expect(screen.getByText('面板會依圖片的明暗自動調整，文字始終清楚。')).toBeInTheDocument();

    // Each step saves; other windows follow the preference.
    act(() => dim.focus());
    await user.keyboard('{ArrowRight}');
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('prefs.update', { wallpaper: { dim: 31 } }),
    );
    await waitFor(() => expect(dim).toHaveAttribute('aria-valuetext', '31%'));

    const fit = screen.getByRole('radiogroup', { name: '顯示方式' });
    await user.click(within(fit).getByRole('radio', { name: '置中' }));
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('prefs.update', { wallpaper: { fit: 'center' } }),
    );

    await user.click(screen.getByRole('button', { name: '移除桌布' }));
    await waitFor(() => expect(screen.queryByRole('slider')).toBeNull());
    expect(calls('wallpaper.clear')).toHaveLength(1);
    expect(screen.getByRole('button', { name: '選擇圖片…' })).toBeInTheDocument();
    unmount();
  });

  it('refuses what is not a picture, or is too large, before sending it', async () => {
    const { fileInput, calls, unmount } = await mount();
    fireEvent.change(fileInput(), {
      target: { files: [picture('notes.png', new TextEncoder().encode('hello'))] },
    });
    expect(await screen.findByText('無法使用這張圖片')).toBeInTheDocument();
    expect(screen.getByText(RULES)).toBeInTheDocument();

    fireEvent.change(fileInput(), {
      target: { files: [picture('huge.png', PNG, 50 * 1024 * 1024 + 1)] },
    });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(screen.getByText(RULES)).toBeInTheDocument();
    expect(calls('wallpaper.set')).toEqual([]);
    unmount();
  });

  it('takes a picture dropped on the window or pasted, lighting the preview for a drop', async () => {
    const { call, unmount } = await mount();
    const preview = screen.getByRole('button', { name: '選擇桌布圖片' });
    await emit({ phase: 'enter', position: { x: 400, y: 400 } });
    expect(preview).toHaveAttribute('data-armed', 'true');
    expect(screen.getByText('放開即可設為桌布')).toBeInTheDocument();
    await emit({ phase: 'drop', files: [{ path: null, file: picture(), name: 'sakura.png' }] });
    expect(preview).not.toHaveAttribute('data-armed');
    await waitFor(() => expect(sent(call)).toEqual([base64Of(PNG)]));

    const pasted = new Uint8Array([...PNG, 1]);
    preview.focus();
    fireEvent.paste(preview, { clipboardData: { files: [picture('pasted.png', pasted)] } });
    await waitFor(() => expect(sent(call)).toEqual([base64Of(PNG), base64Of(pasted)]));
    unmount();
  });

  it('takes a picture far larger than an avatar may be, sent chunk by chunk', {
    timeout: 20_000,
  }, async () => {
    const { fileInput, call, calls, unmount } = await mount();
    const large = new Uint8Array(12 * 1024 * 1024);
    large.set(PNG);
    fireEvent.change(fileInput(), { target: { files: [picture('8k.png', large)] } });
    await waitFor(() => expect(calls('wallpaper.set')).toHaveLength(1), { timeout: 15_000 });
    expect(call).toHaveBeenCalledWith('wallpaper.beginUpload', { size: large.length });
    const offsets = calls('wallpaper.uploadChunk').map(
      ([, params]) => (params as { offset: number }).offset,
    );
    expect(offsets).toEqual([0, 4, 8].map((megabytes) => megabytes * 1024 * 1024));
    expect(screen.queryByText(RULES)).toBeNull();
    unmount();
  });

  it('reads a picture the desktop shell dropped by its path, as large as a wallpaper may be', async () => {
    const { calls, readDroppedImage, unmount } = await mount();
    await emit({ phase: 'enter' });
    await emit({
      phase: 'drop',
      files: [{ path: '/Users/me/Pictures/8k.png', file: null, name: '8k.png' }],
    });
    await waitFor(() => expect(calls('wallpaper.set')).toHaveLength(1));
    expect(readDroppedImage).toHaveBeenCalledExactlyOnceWith(
      '/Users/me/Pictures/8k.png',
      'wallpaper',
    );
    unmount();
  });

  it('says why the wallpaper is hidden while transparency is reduced', async () => {
    setUiPreferences({ reduceTransparency: true });
    const { user, fileInput, unmount } = await mount();
    await user.upload(fileInput(), picture());
    expect(
      await screen.findByText('開啟「降低透明度」或「增加對比」時，不會顯示桌布。'),
    ).toBeInTheDocument();
    expect(screen.getByRole('slider', { name: '暗度' })).toBeInTheDocument();
    unmount();
  });
});
