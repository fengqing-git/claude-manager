import { act, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useListMotion } from './useListMotion';

function List({ items }: { items: readonly string[] | undefined }) {
  const motion = useListMotion(items, (item) => item);
  return (
    <ul {...motion.listProps}>
      {motion.entries.map((entry) => (
        <li key={entry.key} {...motion.rowProps(entry)}>
          {entry.item}
        </li>
      ))}
    </ul>
  );
}

function names(): string[] {
  return screen.queryAllByRole('listitem', { hidden: true }).map((row) => row.textContent ?? '');
}

describe('useListMotion without animations', () => {
  it('lets removed rows go at once', () => {
    const { rerender } = render(<List items={['a', 'b', 'c']} />);
    rerender(<List items={['a', 'c']} />);
    expect(names()).toEqual(['a', 'c']);
  });
});

describe('useListMotion with animations', () => {
  const animate = vi.fn();

  beforeEach(() => {
    vi.useFakeTimers();
    animate.mockReset();
    animate.mockImplementation(() => ({ cancel: vi.fn(), finish: vi.fn(), id: '' }));
    Object.defineProperty(Element.prototype, 'animate', { value: animate, configurable: true });
    Object.defineProperty(Element.prototype, 'getAnimations', {
      value: () => [],
      configurable: true,
    });
  });

  afterEach(() => {
    vi.useRealTimers();
    Reflect.deleteProperty(Element.prototype, 'animate');
    Reflect.deleteProperty(Element.prototype, 'getAnimations');
  });

  it('shows the first items without motion of their own', () => {
    const { rerender } = render(<List items={undefined} />);
    rerender(<List items={['a', 'b']} />);
    expect(names()).toEqual(['a', 'b']);
    expect(animate).not.toHaveBeenCalled();
  });

  it('keeps a removed row in its place, inert, until it has folded away', () => {
    const { rerender } = render(<List items={['a', 'b', 'c']} />);
    rerender(<List items={['a', 'c']} />);
    expect(names()).toEqual(['a', 'b', 'c']);
    const leaving = screen.getByText('b');
    expect(leaving).toHaveAttribute('data-exiting');
    expect(leaving).toHaveAttribute('inert');
    expect(animate).toHaveBeenCalled();

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(names()).toEqual(['a', 'c']);
  });

  it('opens a row added later', () => {
    const { rerender } = render(<List items={['a']} />);
    rerender(<List items={['a', 'b']} />);
    expect(names()).toEqual(['a', 'b']);
    const target = animate.mock.contexts.map((context) => (context as Element).textContent);
    expect(target).toContain('b');
    expect(target).not.toContain('a');
  });

  it('takes back a row added again before it was gone', () => {
    const { rerender } = render(<List items={['a', 'b']} />);
    rerender(<List items={['a']} />);
    rerender(<List items={['a', 'b']} />);
    expect(screen.getByText('b')).not.toHaveAttribute('data-exiting');

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(names()).toEqual(['a', 'b']);
  });

  it('lifts a row above the others only while it glides to its new place', () => {
    // Rows stand 40px apart in the order they are in.
    const place = vi
      .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
      .mockImplementation(function (this: HTMLElement) {
        const index = [...(this.parentElement?.children ?? [])].indexOf(this);
        return { top: index * 40, left: 0, width: 100, height: 40 } as DOMRect;
      });
    const { rerender } = render(<List items={['a', 'b', 'c']} />);
    rerender(<List items={['c', 'a', 'b']} />);
    const moved = screen.getByText('c');
    expect(moved.style.position).toBe('relative');
    expect(moved.style.zIndex).toBe('1');

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(moved.style.position).toBe('');
    expect(moved.style.zIndex).toBe('');
    place.mockRestore();
  });

  it('keeps a row that leaves while still opening clipped until it is gone', () => {
    const { rerender } = render(<List items={['a']} />);
    rerender(<List items={['a', 'b']} />);
    const row = screen.getByText('b');
    expect(row.style.overflow).toBe('hidden');

    act(() => {
      vi.advanceTimersByTime(50);
    });
    rerender(<List items={['a']} />);
    // Past the moment the opening would have ended by itself, while the row still folds.
    act(() => {
      vi.advanceTimersByTime(270);
    });
    expect(screen.getByText('b')).toHaveAttribute('data-exiting');
    expect(row.style.overflow).toBe('hidden');

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(names()).toEqual(['a']);
  });

  it('keeps every leaving row after the neighbour it had', () => {
    const { rerender } = render(<List items={['a', 'b', 'c', 'd']} />);
    rerender(<List items={['b', 'd', 'e']} />);
    expect(names()).toEqual(['a', 'b', 'c', 'd', 'e']);
  });
});
