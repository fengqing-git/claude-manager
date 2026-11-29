import { act, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SshAccessFaces } from './SshAccessFaces';

const accounts = [sampleInstance('work'), sampleInstance('clientA')];

/** A cell of the given width, as the row lays it out. */
function cellOf(width: number) {
  class Observer {
    constructor(private readonly report: ResizeObserverCallback) {}
    observe(target: Element) {
      this.report(
        [{ target, contentRect: { width } } as unknown as ResizeObserverEntry],
        this as unknown as ResizeObserver,
      );
    }
    unobserve() {}
    disconnect() {}
  }
  vi.stubGlobal('ResizeObserver', Observer);
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('SshAccessFaces', () => {
  it('names each account, whether or not its name fits', async () => {
    cellOf(320);
    const { unmount } = renderWithProviders(<SshAccessFaces accounts={accounts} />);
    expect(await screen.findByRole('link', { name: 'Work' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Client A' })).toBeInTheDocument();
    unmount();
  });

  it('moves the names into tooltips when two do not fit', async () => {
    cellOf(120);
    const { unmount } = renderWithProviders(<SshAccessFaces accounts={accounts} />);
    const face = await screen.findByRole('link', { name: 'Client A' });
    act(() => face.focus());
    expect(await screen.findByRole('tooltip')).toHaveTextContent('Client A');
    unmount();
  });

  it('keeps the tooltip away while the names show', async () => {
    cellOf(320);
    const { unmount } = renderWithProviders(<SshAccessFaces accounts={accounts} />);
    const face = await screen.findByRole('link', { name: 'Client A' });
    act(() => face.focus());
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    expect(screen.queryByRole('tooltip')).toBeNull();
    unmount();
  });
});
