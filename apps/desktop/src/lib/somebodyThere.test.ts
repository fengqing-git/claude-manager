import { fireEvent } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { onSomebodyThere } from './somebodyThere';

const inFront = (is: boolean) => vi.spyOn(document, 'hasFocus').mockReturnValue(is);
const pointerAt = (screenX: number) =>
  fireEvent(window, new MouseEvent('pointermove', { screenX, screenY: 5 }));

let stop = () => {};

function wait() {
  const onThere = vi.fn();
  stop = onSomebodyThere(onThere);
  return onThere;
}

beforeEach(() => {
  inFront(true);
});

afterEach(() => {
  stop();
  vi.restoreAllMocks();
});

describe('whether somebody is at the window', () => {
  it('is told by a key, once', () => {
    const onThere = wait();
    fireEvent.keyDown(document.body, { key: 'a' });
    fireEvent.keyDown(document.body, { key: 'b' });
    expect(onThere).toHaveBeenCalledTimes(1);
  });

  it('is told by a pointer that moves, not by one that lies still', () => {
    const onThere = wait();
    pointerAt(10);
    pointerAt(10);
    expect(onThere).not.toHaveBeenCalled();
    pointerAt(11);
    expect(onThere).toHaveBeenCalledTimes(1);
  });

  it('is told as the window comes to the front, and by nothing before', () => {
    inFront(false);
    const onThere = wait();
    fireEvent(window, new Event('blur'));
    pointerAt(10);
    pointerAt(11);
    expect(onThere).not.toHaveBeenCalled();
    inFront(true);
    fireEvent(window, new Event('focus'));
    expect(onThere).toHaveBeenCalledTimes(1);
  });

  it('is asked no more once nobody waits for it', () => {
    const onThere = wait();
    stop();
    fireEvent.keyDown(document.body, { key: 'a' });
    expect(onThere).not.toHaveBeenCalled();
  });
});
