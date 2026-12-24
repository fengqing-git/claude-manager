import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatImages } from './ChatImages';
import { send } from './chatRoute';
import { useChatStore } from './chatStore';
import { showChat } from './chatTestKit';
import { receiveHistory } from './history/historyStore';
import { imageUrl } from './kit/imageBlobs';

vi.mock('./chatRoute', async (original) => ({
  ...(await original<typeof import('./chatRoute')>()),
  send: vi.fn(),
}));

const TAB = 'tab';
let nextUrl = 0;

beforeEach(() => {
  vi.mocked(send).mockClear();
  URL.createObjectURL = vi.fn(() => `blob:test-${nextUrl++}`);
  URL.revokeObjectURL = vi.fn();
});

function lastRequest() {
  const call = vi.mocked(send).mock.calls.at(-1);
  return call?.[1] as { type: string; requestId: string; id: string; ref: string; index: number };
}

/** The bytes of a saved image that was asked for. */
function deliver(requestId: string) {
  receiveHistory(TAB, { type: 'history_image_chunk', requestId, data: 'QUJD' });
  receiveHistory(TAB, {
    type: 'history_image_end',
    requestId,
    chunks: 1,
    mediaType: 'image/png',
  });
}

describe('ChatImages', () => {
  it('shows one image on its own and several as tiles', async () => {
    const layout = async (count: number) => {
      const urls = Array.from({ length: count }, (_, index) =>
        imageUrl(new Blob([String(index)], { type: 'image/png' })),
      );
      const view = renderWithProviders(<ChatImages tabId={TAB} images={urls} />);
      const [first] = await screen.findAllByRole('button', { name: '放大圖片' });
      const value = first?.closest('[data-layout]')?.getAttribute('data-layout');
      view.unmount();
      return value;
    };
    expect(await layout(1)).toBe('single');
    expect(await layout(3)).toBe('tiles');
  });

  it('opens an image large and closes it again', async () => {
    const url = imageUrl(new Blob(['x'], { type: 'image/png' }));
    renderWithProviders(<ChatImages tabId={TAB} images={[url]} />);
    await userEvent.click(await screen.findByRole('button', { name: '放大圖片' }));
    expect(await screen.findByRole('dialog', { name: '圖片檢視' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '關閉' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('moves between the images of a message', async () => {
    const urls = [
      imageUrl(new Blob(['a'], { type: 'image/png' })),
      imageUrl(new Blob(['b'], { type: 'image/png' })),
    ];
    renderWithProviders(<ChatImages tabId={TAB} images={urls} />);
    const [first] = await screen.findAllByRole('button', { name: '放大圖片' });
    await userEvent.click(first as HTMLElement);
    expect(await screen.findByText('1 / 2')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '上一張' })).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '下一張' }));
    expect(await screen.findByText('2 / 2')).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole('button', { name: '上一張' }), { key: 'ArrowLeft' });
    expect(await screen.findByText('1 / 2')).toBeInTheDocument();
  });

  it('stays open for a click on the image and closes for one beside it', async () => {
    const url = imageUrl(new Blob(['x'], { type: 'image/png' }));
    renderWithProviders(<ChatImages tabId={TAB} images={[url]} />);
    await userEvent.click(await screen.findByRole('button', { name: '放大圖片' }));
    const dialog = await screen.findByRole('dialog', { name: '圖片檢視' });
    const image = dialog.querySelector('img') as HTMLImageElement;
    const stage = image.parentElement as HTMLElement;
    fireEvent.pointerDown(image, { button: 0 });
    // A captured pointer's release lands on the stage, wherever the press was.
    fireEvent.pointerUp(stage);
    expect(screen.getByRole('dialog', { name: '圖片檢視' })).toBeInTheDocument();
    fireEvent.pointerDown(stage, { button: 0 });
    fireEvent.pointerUp(stage);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('answers its keys wherever focus sits inside it', async () => {
    const url = imageUrl(new Blob(['x'], { type: 'image/png' }));
    renderWithProviders(<ChatImages tabId={TAB} images={[url]} />);
    await userEvent.click(await screen.findByRole('button', { name: '放大圖片' }));
    const dialog = await screen.findByRole('dialog', { name: '圖片檢視' });
    const image = dialog.querySelector('img') as HTMLImageElement;
    Object.defineProperty(image, 'naturalWidth', { value: 4000 });
    Object.defineProperty(image, 'naturalHeight', { value: 2000 });
    fireEvent.load(image);
    fireEvent.keyDown(dialog, { key: '1' });
    expect(await screen.findByText('100%')).toBeInTheDocument();
    fireEvent.keyDown(document.body, { key: '+' });
    expect(await screen.findByText('150%')).toBeInTheDocument();
  });

  it('asks for a saved image, holds its place, then shows it', async () => {
    const saved = { session: 'session', ref: 'message-a', count: 1 };
    renderWithProviders(<ChatImages tabId={TAB} saved={saved} />);
    await waitFor(() => expect(send).toHaveBeenCalled());
    const request = lastRequest();
    expect(request).toMatchObject({
      type: 'read_image',
      id: 'session',
      ref: 'message-a',
      index: 0,
    });
    expect(screen.queryByRole('button', { name: '放大圖片' })).not.toBeInTheDocument();
    deliver(request.requestId);
    expect(await screen.findByRole('button', { name: '放大圖片' })).toBeInTheDocument();
  });

  it('gives a saved image its own room while it is on its way, and once it is there', async () => {
    const sizes = [{ width: 1600, height: 1000 }];
    const saved = { session: 'session', ref: 'message-sized', count: 1, sizes };
    const { container } = renderWithProviders(<ChatImages tabId={TAB} saved={saved} />);
    await waitFor(() => expect(send).toHaveBeenCalled());
    const placeholder = container.querySelector('[data-layout="single"] > .loading');
    expect(placeholder).toHaveAttribute('data-sized');
    expect(placeholder).toHaveAttribute('style', 'aspect-ratio: 1600 / 1000;');
    deliver(lastRequest().requestId);
    const button = await screen.findByRole('button', { name: '放大圖片' });
    expect(container.querySelector('.loading')).toBeNull();
    // Not loaded yet, the image has its proportions from these.
    const image = button.querySelector('img');
    expect(image).toHaveAttribute('width', '1600');
    expect(image).toHaveAttribute('height', '1000');
  });

  it('keeps the usual room for one of several whose size is not known', async () => {
    const sizes = [null, { width: 300, height: 900 }];
    const saved = { session: 'session', ref: 'message-half', count: 2, sizes };
    const { container } = renderWithProviders(<ChatImages tabId={TAB} saved={saved} />);
    await waitFor(() => expect(send).toHaveBeenCalled());
    const [unsaid, said] = container.querySelectorAll('.loading');
    expect(unsaid).not.toHaveAttribute('data-sized');
    expect(unsaid).not.toHaveAttribute('style');
    expect(said).toHaveAttribute('style', 'aspect-ratio: 300 / 900;');
    deliver(lastRequest().requestId);
    await waitFor(() => expect(lastRequest().index).toBe(1));
    deliver(lastRequest().requestId);
    await waitFor(() => expect(container.querySelectorAll('img')).toHaveLength(2));
    const [first, second] = container.querySelectorAll('img');
    expect(first).not.toHaveAttribute('width');
    expect(second).toHaveAttribute('width', '300');
  });

  it('offers another try when a saved image cannot be read', async () => {
    const saved = { session: 'session', ref: 'message-b', count: 1 };
    renderWithProviders(<ChatImages tabId={TAB} saved={saved} />);
    await waitFor(() => expect(send).toHaveBeenCalled());
    receiveHistory(TAB, { type: 'history_failed', requestId: lastRequest().requestId });
    const retry = await screen.findByRole('button', { name: /讀不到這張圖片/ });
    vi.mocked(send).mockClear();
    await userEvent.click(retry);
    await waitFor(() => expect(send).toHaveBeenCalled());
  });

  it('takes its room at once when its tab is back, so that nothing under it moves', async () => {
    const url = imageUrl(new Blob(['x'], { type: 'image/png' }));
    const draw = async () => {
      const view = renderWithProviders(<ChatImages tabId={TAB} images={[url]} />);
      const button = await screen.findByRole('button', { name: '放大圖片' });
      return { image: button.querySelector('img') as HTMLImageElement, unmount: view.unmount };
    };
    const first = await draw();
    expect(first.image).not.toHaveAttribute('width');
    Object.defineProperty(first.image, 'naturalWidth', { value: 1600 });
    Object.defineProperty(first.image, 'naturalHeight', { value: 1000 });
    fireEvent.load(first.image);
    first.unmount();
    const again = await draw();
    expect(again.image).toHaveAttribute('width', '1600');
    expect(again.image).toHaveAttribute('height', '1000');
    again.unmount();
    // A closed tab's are forgotten with it.
    showChat(TAB);
    useChatStore.setState({ chats: {} });
    expect((await draw()).image).not.toHaveAttribute('width');
  });

  it('shows nothing without images', async () => {
    const { container } = renderWithProviders(<ChatImages tabId={TAB} />);
    await waitFor(() => expect(container.querySelector('img')).toBeNull());
  });
});
