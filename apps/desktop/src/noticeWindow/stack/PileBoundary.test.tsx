import { act, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { FakeShell } from '../testing/fakeShell';
import { approval } from '../testing/notices';
import { show } from '../testing/page';
import { PileBoundary } from './PileBoundary';

function Cards({ isBroken }: { isBroken: boolean }) {
  if (isBroken) throw new Error('cannot be drawn');
  return <p>cards</p>;
}

// React says each error it catches in the console.
beforeEach(() => {
  vi.spyOn(console, 'error').mockImplementation(() => {});
});

describe('cards that cannot be drawn', () => {
  it('leave the corner free, and are tried again once there is something else to draw', () => {
    const shell = new FakeShell();
    const tree = (of: number, isBroken: boolean) => (
      <PileBoundary shell={shell} of={of}>
        <Cards isBroken={isBroken} />
      </PileBoundary>
    );
    const { rerender } = render(tree(1, false));
    expect(screen.getByText('cards')).toBeInTheDocument();
    expect(shell.boxes).toEqual([]);

    rerender(tree(1, true));
    expect(screen.queryByText('cards')).toBeNull();
    expect(shell.boxes).toEqual([[]]);
    expect(shell.keyboards).toEqual([false]);

    // The same ones would fail the same way.
    rerender(tree(1, false));
    expect(screen.queryByText('cards')).toBeNull();
    rerender(tree(2, false));
    expect(screen.getByText('cards')).toBeInTheDocument();
  });

  it('leave it free too when what keeps them is what fails', () => {
    const { shell } = show([approval('a')]);
    expect(screen.getByRole('article')).toBeInTheDocument();
    expect(shell.boxes.at(-1)).not.toEqual([]);
    act(() => shell.say({ kind: 'notices', notices: null as never }));
    expect(screen.queryByRole('article')).toBeNull();
    expect(shell.boxes.at(-1)).toEqual([]);
    expect(shell.keyboards.at(-1)).toBe(false);
  });
});
