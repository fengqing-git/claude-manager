import { act, render, screen } from '@testing-library/react';
import { useRef } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { requestLeadFocus, useLeadFocusTarget } from './focusLead';

function Box({ goal }: { goal?: string }) {
  const field = useRef<HTMLTextAreaElement>(null);
  useLeadFocusTarget(field, goal);
  return <textarea ref={field} aria-label={`box ${goal ?? 'new'}`} />;
}

/** Lets the focus that waits a frame land. */
const frame = () => act(() => new Promise((resolve) => requestAnimationFrame(resolve)));

afterEach(() => {
  vi.useRealTimers();
});

describe('moving the keyboard to 監工’s box', () => {
  it('goes to the box of the goal asked for, not another one on the page', async () => {
    render(
      <>
        <Box goal="g1" />
        <Box goal="g2" />
      </>,
    );
    requestLeadFocus('g2');
    await frame();
    expect(screen.getByRole('textbox', { name: 'box g2' })).toHaveFocus();
  });

  it('waits for the goal’s box to show, and a box of another goal never takes it', async () => {
    const { rerender } = render(<Box goal="g1" />);
    requestLeadFocus('g2');
    await frame();
    expect(screen.getByRole('textbox', { name: 'box g1' })).not.toHaveFocus();
    rerender(<Box goal="g2" />);
    await frame();
    expect(screen.getByRole('textbox', { name: 'box g2' })).toHaveFocus();
  });

  it('lapses when no box takes it in a moment', async () => {
    vi.useFakeTimers({ toFake: ['Date'], shouldAdvanceTime: true });
    const { rerender } = render(<div />);
    requestLeadFocus('g3');
    vi.setSystemTime(Date.now() + 5000);
    rerender(<Box goal="g3" />);
    await frame();
    expect(screen.getByRole('textbox', { name: 'box g3' })).not.toHaveFocus();
  });

  it('takes the focus again after a closing sheet gave it back elsewhere', async () => {
    render(
      <>
        <button type="button">opener</button>
        <Box goal="g4" />
      </>,
    );
    requestLeadFocus('g4');
    await frame();
    const box = screen.getByRole('textbox', { name: 'box g4' });
    expect(box).toHaveFocus();
    // What a sheet does as it goes: the focus back on what opened it.
    screen.getByRole('button', { name: 'opener' }).focus();
    await act(() => new Promise((resolve) => setTimeout(resolve, 450)));
    expect(box).toHaveFocus();
  });
});
