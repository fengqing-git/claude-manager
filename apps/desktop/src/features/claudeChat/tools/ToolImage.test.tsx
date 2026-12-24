import { fireEvent, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { LinkAccountProvider } from '@/features/accounts/browser/webLinks';
import { createMockConnection } from '@/ipc/mock';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { groupRows, TranscriptFrame } from '../ChatTranscript';
import type { ToolItem } from '../chatModel';
import { PictureStage } from '../pictures/PictureStage';
import { ToolImage } from './ToolImage';

// One transparent pixel.
const PNG =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=';
const BROKEN = '這張圖片顯示不出來，檔案可能壞了或不完整。';
const TOO_LARGE = '圖片太大，沒有顯示縮圖';

beforeEach(() => {
  URL.createObjectURL = vi.fn(() => 'blob:tool-image');
  URL.revokeObjectURL = vi.fn();
});

describe('ToolImage', () => {
  it('shows the image a Read gave back, small, and opens it in the viewer', async () => {
    const { user, unmount } = renderWithProviders(
      <PictureStage>
        <ToolImage
          name="zoom.png"
          detail={{ kind: 'image', mediaType: 'image/png', data: PNG, bytes: 68 }}
        />
      </PictureStage>,
    );
    const image = await screen.findByRole('img', { name: 'zoom.png 的縮圖' });
    expect(image).toHaveAttribute('src', 'blob:tool-image');
    const blob = vi.mocked(URL.createObjectURL).mock.calls[0]?.[0] as Blob;
    expect(blob.type).toBe('image/png');
    await user.click(screen.getByRole('button', { name: /放大圖片/ }));
    expect(await screen.findByRole('dialog', { name: '圖片檢視' })).toBeInTheDocument();
    unmount();
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:tool-image');
  });

  it('says so when the image was too large to bring along', async () => {
    renderWithProviders(
      <ToolImage
        name="big.png"
        detail={{ kind: 'image', mediaType: 'image/png', data: null, bytes: 812_345 }}
      />,
    );
    expect(await screen.findByText(TOO_LARGE)).toBeInTheDocument();
    expect(screen.queryByRole('img')).toBeNull();
  });

  it('shows nothing for bytes let go of to save memory', async () => {
    renderWithProviders(
      <div data-testid="body">
        <ToolImage
          name="old.png"
          detail={{ kind: 'image', mediaType: 'image/png', data: null, bytes: 1200 }}
        />
      </div>,
    );
    expect(await screen.findByTestId('body')).toBeEmptyDOMElement();
  });

  it('says so in the place of an image that cannot be drawn', async () => {
    renderWithProviders(
      <ToolImage
        name="half.png"
        detail={{ kind: 'image', mediaType: 'image/png', data: PNG, bytes: 68 }}
      />,
    );
    const image = await screen.findByRole('img', { name: 'half.png 的縮圖' });
    expect(screen.queryByText(BROKEN)).toBeNull();
    fireEvent.error(image);
    expect(screen.getByText(BROKEN)).toBeInTheDocument();
    expect(screen.queryByRole('img')).toBeNull();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('says so for bytes that are no image at all', async () => {
    renderWithProviders(
      <ToolImage
        name="bad.png"
        detail={{ kind: 'image', mediaType: 'image/png', data: '!!!!', bytes: 3 }}
      />,
    );
    expect(await screen.findByText(BROKEN)).toBeInTheDocument();
    expect(screen.queryByText(TOO_LARGE)).toBeNull();
  });

  // Half written as Claude read it, the file is most likely whole by now.
  it('opens the file of an image that cannot be drawn, where that is known', async () => {
    const path = '/Users/me/Developer/app/half.png';
    const read: ToolItem = {
      kind: 'tool',
      id: 'read-half',
      tool: 'Read',
      input: { file_path: path },
      state: 'done',
      output: '',
      detail: { kind: 'image', mediaType: 'image/png', data: PNG, bytes: 1200 },
    };
    const account = sampleInstance('work').instance.id;
    const connection = createMockConnection({ live: false, latency: 0 });
    const whole = Uint8Array.from(atob(PNG), (byte) => byte.charCodeAt(0));
    const readPicture = vi
      .spyOn(connection.host, 'readSharedImage')
      .mockResolvedValue(new Blob([whole]));
    const { user } = renderWithProviders(
      <LinkAccountProvider value={account}>
        <TranscriptFrame
          tabId="tab"
          rows={groupRows([read])}
          isRunning={false}
          isLive
          onShowTerminal={() => {}}
        />
      </LinkAccountProvider>,
      { connection },
    );
    await user.click(await screen.findByRole('button', { name: /讀取了/ }));
    fireEvent.error(await screen.findByRole('img', { name: 'half.png 的縮圖' }));
    const open = screen.getByRole('button', { name: /^打開圖片/ });
    expect(open).toHaveAccessibleName('打開圖片 1.2 kB');
    expect(screen.queryByText(BROKEN)).toBeNull();
    await user.click(open);
    expect(readPicture.mock.calls).toEqual([[account, path]]);
    expect(await screen.findByRole('dialog', { name: '圖片檢視' })).toBeInTheDocument();
  });
});
