// The shell is a fake throughout: no test may touch the clipboard of whoever runs it.
import { fireEvent, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { LinkedWindowProvider } from '@/features/linkedWindow/linkedWindow';
import { apiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import { mockLinkedWindow } from '@/ipc/mock/linkedWindow';
import { renderWithProviders } from '@/test/renderWithProviders';
import { toastQueue } from '@/ui/Toast';
import { ImageViewer } from './ImageViewer';
import { imageUrl, releaseImage } from './imageBlobs';

const PNG = Uint8Array.from([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10]);
let url = '';

async function view() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const copyImage = vi.spyOn(connection.host, 'copyImage').mockResolvedValue();
  const { user } = renderWithProviders(
    <>
      <p>words behind it</p>
      <ImageViewer images={[url]} index={0} onIndexChange={() => {}} onClose={() => {}} />
    </>,
    { connection },
  );
  const copy = await screen.findByRole('button', { name: '複製' });
  return { user, copy, copyImage };
}

const select = (text: string) =>
  window.getSelection()?.selectAllChildren(screen.getByText(text, { ignore: '[inert] *' }));

beforeEach(() => {
  URL.createObjectURL = vi.fn(() => 'blob:picture');
  URL.revokeObjectURL = vi.fn();
  url = imageUrl(new Blob([PNG], { type: 'image/png' }));
});
afterEach(() => {
  window.getSelection()?.removeAllRanges();
  releaseImage(url);
  toastQueue.clear();
});

describe('a picture that cannot be drawn', () => {
  const SAID = '這張圖片顯示不出來，檔案可能壞了或不完整。';
  const picture = () => {
    const image = screen.getByRole('dialog', { name: '圖片檢視' }).querySelector('img');
    if (!image) throw new Error('no image');
    return image;
  };

  it('says so in its place, and offers only what still makes sense', async () => {
    const { copyImage } = await view();
    expect(screen.queryByText(SAID)).toBeNull();
    fireEvent.error(picture());
    expect(screen.getByRole('alert')).toHaveTextContent(SAID);
    expect(screen.queryByRole('button', { name: '複製' })).toBeNull();
    expect(screen.queryByRole('button', { name: '放大' })).toBeNull();
    expect(screen.getByRole('button', { name: '下載' })).toBeInTheDocument();
    fireEvent.keyDown(document.body, { key: 'c', metaKey: true });
    expect(copyImage).not.toHaveBeenCalled();
  });

  it('keeps the others of its message in reach', async () => {
    function Viewer() {
      const [index, setIndex] = useState(0);
      return (
        <ImageViewer
          images={[url, 'blob:whole']}
          index={index}
          onIndexChange={setIndex}
          onClose={() => {}}
        />
      );
    }
    const { user } = renderWithProviders(<Viewer />);
    await screen.findByRole('dialog');
    fireEvent.error(picture());
    await user.click(screen.getByRole('button', { name: '下一張' }));
    expect(screen.queryByText(SAID)).toBeNull();
    expect(screen.getByRole('button', { name: '複製' })).toBeInTheDocument();
  });
});

describe('copying the picture in view', () => {
  it('puts it on the clipboard only when asked to', async () => {
    const { user, copy, copyImage } = await view();
    expect(copyImage).not.toHaveBeenCalled();
    await user.click(copy);
    expect(await screen.findByText('圖片已複製')).toBeInTheDocument();
    expect(copyImage.mock.calls).toEqual([[PNG]]);
  });

  it.each([{ metaKey: true }, { ctrlKey: true }])(
    'copies it with %o and C, once a press',
    async (held) => {
      const { copyImage } = await view();
      fireEvent.keyDown(document.body, { key: 'c', ...held });
      await waitFor(() => expect(copyImage).toHaveBeenCalledTimes(1));
      expect(await screen.findByText('圖片已複製')).toBeInTheDocument();
      fireEvent.keyDown(document.body, { key: 'c', repeat: true, ...held });
      fireEvent.keyDown(document.body, { key: 'c', shiftKey: true, ...held });
      fireEvent.keyDown(document.body, { key: 'c' });
      expect(copyImage).toHaveBeenCalledTimes(1);
    },
  );

  it('leaves ⌘C to the words selected in it, not to those left selected behind it', async () => {
    window.getSelection()?.selectAllChildren(document.body);
    const { copyImage } = await view();
    expect(window.getSelection()?.isCollapsed ?? true).toBe(true);
    select('100%');
    const pressed = fireEvent.keyDown(document.body, { key: 'c', metaKey: true });
    // Not taken: the browser copies the words.
    expect(pressed).toBe(true);
    expect(copyImage).not.toHaveBeenCalled();
  });

  it.each([
    [
      apiError('invalid_request', 'too large', { reason: 'tooLarge' }),
      '圖片太大，不能複製。可以下載後使用。',
    ],
    [apiError('internal', 'clipboard'), '圖片沒有複製成功，請再試一次。'],
  ])('says why it was not copied', async (error, words) => {
    const { user, copy, copyImage } = await view();
    copyImage.mockRejectedValueOnce(error);
    await user.click(copy);
    expect(await screen.findByText(words)).toBeInTheDocument();
    expect(screen.queryByText('圖片已複製')).toBeNull();
    // It may be tried again.
    await user.click(copy);
    expect(await screen.findByText('圖片已複製')).toBeInTheDocument();
  });
});

describe('a picture downloaded', () => {
  const SHOW = { name: '在 Finder 中顯示' };

  async function download(isLinked: boolean) {
    const connection = createMockConnection({ live: false, latency: 0 });
    vi.spyOn(connection.host, 'saveImage').mockResolvedValue('/Users/me/Downloads/picture.png');
    const revealInFinder = vi.spyOn(connection.host, 'revealInFinder').mockResolvedValue();
    const { user } = renderWithProviders(
      <LinkedWindowProvider value={isLinked ? mockLinkedWindow('Ada') : null}>
        <ImageViewer images={[url]} index={0} onIndexChange={() => {}} onClose={() => {}} />
      </LinkedWindowProvider>,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: '下載' }));
    expect(await screen.findByText('圖片已儲存')).toBeInTheDocument();
    return { user, revealInFinder };
  }

  it('can be shown where it was saved', async () => {
    const { user, revealInFinder } = await download(false);
    await user.click(screen.getByRole('button', SHOW));
    expect(revealInFinder.mock.calls).toEqual([['/Users/me/Downloads/picture.png']]);
  });

  it('offers no button that does nothing in a window that shows another computer', async () => {
    await download(true);
    expect(screen.queryByRole('button', SHOW)).toBeNull();
  });
});
