import { fireEvent, screen } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SidebarResizer } from './SidebarResizer';
import type { SidebarSize } from './sidebarSize';

function Harness({ onChange }: { onChange: (width: number | null) => void }) {
  const [size, setSize] = useState<SidebarSize>({ width: 196, collapsed: false });
  return (
    <SidebarResizer
      size={size}
      controls="sidebar"
      isResizing={false}
      onPreview={() => {}}
      onChange={(next, width) => {
        setSize(next);
        onChange(width);
      }}
    />
  );
}

describe('the sidebar edge', () => {
  it('resizes and hides from the keyboard, and resets on double-click', async () => {
    const onChange = vi.fn();
    const { user, unmount } = renderWithProviders(<Harness onChange={onChange} />);
    const edge = await screen.findByRole('separator', { name: '調整側邊欄寬度' });
    expect(edge).toHaveAttribute('aria-valuenow', '196');
    expect(edge).toHaveAttribute('aria-controls', 'sidebar');

    edge.focus();
    await user.keyboard('{ArrowLeft}');
    expect(edge).toHaveAttribute('aria-valuetext', '180 像素');
    await user.keyboard('{End}');
    expect(edge).toHaveAttribute('aria-valuenow', '320');

    fireEvent.doubleClick(edge);
    expect(edge).toHaveAttribute('aria-valuenow', '224');
    expect(onChange).toHaveBeenLastCalledWith(null);

    await user.keyboard('{Home}{ArrowLeft}');
    expect(edge).toHaveAttribute('aria-valuetext', '已隱藏');
    expect(onChange).toHaveBeenLastCalledWith(180);
    unmount();
  });
});
