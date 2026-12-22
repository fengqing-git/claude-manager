import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { QUIET_MS, useGuard } from './useGuard';

function Guarded(props: { stamp: string | null; movesFor?: number; onPress: () => void }) {
  const guard = useGuard(props.stamp, props.movesFor);
  return (
    <div {...guard}>
      <button type="button" onClick={props.onPress}>
        Allow
      </button>
    </div>
  );
}

function setup(stamp: string | null, movesFor = 0) {
  const onPress = vi.fn();
  const view = render(<Guarded stamp={stamp} movesFor={movesFor} onPress={onPress} />);
  const button = screen.getByRole('button');
  return {
    onPress,
    press: () => {
      fireEvent.pointerDown(button);
      fireEvent.click(button);
    },
    button,
    change: (next: string | null, moves = 0) =>
      view.rerender(<Guarded stamp={next} movesFor={moves} onPress={onPress} />),
  };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe('presses that come too soon', () => {
  it('do nothing for 0.6 seconds after the card came', () => {
    expect(QUIET_MS).toBe(600);
    const { press, onPress } = setup('a');
    press();
    vi.advanceTimersByTime(599);
    press();
    expect(onPress).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    press();
    expect(onPress).toHaveBeenCalledOnce();
  });

  it('do nothing again once something else came under the pointer', () => {
    const { press, change, onPress } = setup('a');
    vi.advanceTimersByTime(600);
    change('b');
    vi.advanceTimersByTime(599);
    press();
    expect(onPress).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    press();
    expect(onPress).toHaveBeenCalledOnce();
  });

  it('do nothing while things still move, and 0.6 seconds more', () => {
    const { press, change, onPress } = setup('a');
    vi.advanceTimersByTime(600);
    change('b', 260);
    vi.advanceTimersByTime(859);
    press();
    expect(onPress).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    press();
    expect(onPress).toHaveBeenCalledOnce();
  });

  it('do nothing while the window is not in sight', () => {
    const { press, change, onPress } = setup(null);
    vi.advanceTimersByTime(60_000);
    press();
    expect(onPress).not.toHaveBeenCalled();
    change('a');
    vi.advanceTimersByTime(600);
    press();
    expect(onPress).toHaveBeenCalledOnce();
  });

  it('do nothing when the finger went down on what stood there before', () => {
    const { button, change, onPress } = setup('a');
    vi.advanceTimersByTime(550);
    fireEvent.pointerDown(button);
    vi.advanceTimersByTime(200);
    fireEvent.click(button);
    expect(onPress).not.toHaveBeenCalled();

    vi.advanceTimersByTime(600);
    fireEvent.pointerDown(button);
    change('b');
    fireEvent.click(button);
    expect(onPress).not.toHaveBeenCalled();
  });

  it('are judged the same from the keyboard, and a key held down never presses', () => {
    const { button, onPress } = setup('a');
    const enter = (isHeld: boolean) => {
      fireEvent.keyDown(button, { key: 'Enter', repeat: isHeld });
      fireEvent.click(button);
    };
    enter(false);
    vi.advanceTimersByTime(600);
    enter(true);
    expect(onPress).not.toHaveBeenCalled();
    enter(false);
    expect(onPress).toHaveBeenCalledOnce();
  });
});
