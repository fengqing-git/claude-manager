import { screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { PictureStage } from '../pictures/PictureStage';
import { ToolImage } from './ToolImage';

// One transparent pixel.
const PNG =
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=';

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
    expect(await screen.findByText('圖片太大，沒有顯示縮圖')).toBeInTheDocument();
    expect(screen.queryByRole('img')).toBeNull();
  });

  it('shows nothing for bytes let go of to save memory, nor for bytes that are no image', async () => {
    const { container } = renderWithProviders(
      <ToolImage
        name="old.png"
        detail={{ kind: 'image', mediaType: 'image/png', data: null, bytes: 1200 }}
      />,
    );
    await waitFor(() => expect(container.querySelector('p, img, button')).toBeNull());
    renderWithProviders(
      <ToolImage
        name="bad.png"
        detail={{ kind: 'image', mediaType: 'image/png', data: '!!!!', bytes: 3 }}
      />,
    );
    expect(screen.queryByRole('img')).toBeNull();
  });
});
