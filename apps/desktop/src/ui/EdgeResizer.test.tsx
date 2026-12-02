import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { EdgeResizer } from './EdgeResizer';

const limits = { min: 300, default: 340, max: 520 };
const words = { name: 'Resize rail', hint: 'Drag', keys: 'Arrows', value: () => '' };

function edge(side: 'start' | 'end' = 'end', width = 340) {
  const onPreview = vi.fn();
  const onChange = vi.fn();
  render(
    <EdgeResizer
      size={{ width, collapsed: false }}
      limits={limits}
      controls="rail"
      isResizing={false}
      words={words}
      canHide={false}
      side={side}
      onPreview={onPreview}
      onChange={onChange}
    />,
  );
  return { separator: screen.getByRole('separator', { name: 'Resize rail' }), onPreview, onChange };
}

const pointer = (clientX: number) => ({ pointerId: 1, button: 0, clientX });

describe('an edge on the left of its column', () => {
  it('says what it controls and how wide it is', () => {
    const { separator } = edge();
    expect(separator).toHaveAttribute('aria-orientation', 'vertical');
    expect(separator).toHaveAttribute('aria-valuenow', '340');
    expect(separator).toHaveAttribute('aria-valuemin', '300');
    expect(separator).toHaveAttribute('aria-valuemax', '520');
    expect(separator).toHaveAttribute('tabindex', '0');
  });

  it('widens the column as it is dragged left, shows each step, and keeps where it ends', () => {
    const { separator, onPreview, onChange } = edge();
    fireEvent.pointerDown(separator, pointer(800));
    fireEvent.pointerMove(separator, pointer(798));
    // Under the threshold a press is no drag yet.
    expect(onPreview).not.toHaveBeenCalled();
    fireEvent.pointerMove(separator, pointer(760));
    expect(onPreview).toHaveBeenLastCalledWith({ width: 380, collapsed: false });
    fireEvent.pointerMove(separator, pointer(100));
    expect(onPreview).toHaveBeenLastCalledWith({ width: 520, collapsed: false });
    fireEvent.pointerUp(separator, pointer(100));
    expect(onPreview).toHaveBeenLastCalledWith(null);
    expect(onChange).toHaveBeenCalledWith({ width: 520, collapsed: false }, 520);
  });

  it('lets a cancelled drag go back without keeping anything', () => {
    const { separator, onPreview, onChange } = edge();
    fireEvent.pointerDown(separator, pointer(800));
    fireEvent.pointerMove(separator, pointer(700));
    fireEvent.pointerCancel(separator, pointer(700));
    expect(onPreview).toHaveBeenLastCalledWith(null);
    expect(onChange).not.toHaveBeenCalled();
  });

  it('moves with the keys, the bigger steps with Shift, to the ends and back to its default', () => {
    const { separator, onChange } = edge('end', 400);
    fireEvent.keyDown(separator, { key: 'ArrowLeft' });
    expect(onChange).toHaveBeenLastCalledWith({ width: 416, collapsed: false }, 416);
    fireEvent.keyDown(separator, { key: 'ArrowRight', shiftKey: true });
    expect(onChange).toHaveBeenLastCalledWith({ width: 336, collapsed: false }, 336);
    fireEvent.keyDown(separator, { key: 'Home' });
    expect(onChange).toHaveBeenLastCalledWith({ width: 300, collapsed: false }, 300);
    fireEvent.keyDown(separator, { key: 'End' });
    expect(onChange).toHaveBeenLastCalledWith({ width: 520, collapsed: false }, 520);
    fireEvent.keyDown(separator, { key: 'Enter' });
    expect(onChange).toHaveBeenLastCalledWith({ width: 340, collapsed: false }, null);
  });

  it('returns to its default on a double-click', () => {
    const { separator, onChange } = edge();
    fireEvent.doubleClick(separator);
    expect(onChange).toHaveBeenCalledWith({ width: 340, collapsed: false }, null);
  });
});

describe('an edge on the right of its column', () => {
  it('widens the column as it is dragged right', () => {
    const { separator, onChange } = edge('start');
    fireEvent.pointerDown(separator, pointer(300));
    fireEvent.pointerMove(separator, pointer(340));
    fireEvent.pointerUp(separator, pointer(340));
    expect(onChange).toHaveBeenCalledWith({ width: 380, collapsed: false }, 380);
  });
});
