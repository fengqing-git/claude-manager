import { act, render, screen } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it } from 'vitest';
import { keepsToastsAbove, useToastFoot } from './toastFoot';

interface Place {
  top: number;
  left: number;
  width: number;
}

const width = window.innerWidth;
afterEach(() => {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
});

/** jsdom lays nothing out: `element` says that it is at `place` inside `parent`. */
function put(element: HTMLElement, place: Place, parent: HTMLElement | null = null): void {
  Object.defineProperties(element, {
    offsetTop: { configurable: true, value: place.top },
    offsetLeft: { configurable: true, value: place.left },
    offsetWidth: { configurable: true, value: place.width },
    offsetParent: { configurable: true, value: parent },
  });
}

/** A message box, with `padding` at its right, and inside a drawer when there is one. */
function Box({ padding = 0, drawer, ...place }: Place & { padding?: number; drawer?: Place }) {
  const ref = (box: HTMLElement | null) => {
    if (box) {
      const parent = drawer ? document.createElement('div') : null;
      if (parent && drawer) put(parent, drawer);
      put(box, place, parent);
    }
    return keepsToastsAbove(box);
  };
  return <div ref={ref} style={{ paddingRight: padding }} />;
}

function Foot() {
  return <output>{useToastFoot()}</output>;
}

const page = (boxes: ReactNode) => (
  <>
    {boxes}
    <Foot />
  </>
);
const foot = () => Number(screen.getByRole('status').textContent);

// The window is 1024 × 768 here, so the toasts and the gap beside them start 614 from its left.
describe('how far from the window’s foot a question stands', () => {
  it('is nothing with no message box in its way', () => {
    const { rerender } = render(page(null));
    expect(foot()).toBe(0);
    // It ends before the toasts start.
    rerender(page(<Box top={640} left={0} width={600} />));
    expect(foot()).toBe(0);
    // Only the room beside it goes on under them.
    rerender(page(<Box top={640} left={0} width={650} padding={44} />));
    expect(foot()).toBe(0);
    // It is in a drawer that is folded away.
    rerender(page(<Box top={640} left={700} width={0} />));
    expect(foot()).toBe(0);
  });

  it('clears the highest box in its way, and nothing once those are gone', () => {
    const wide = <Box key="wide" top={640} left={300} width={724} />;
    const tall = <Box key="tall" top={560} left={632} width={384} />;
    const { rerender } = render(page([wide, tall]));
    expect(foot()).toBe(768 - 560 + 10);
    rerender(page([wide]));
    expect(foot()).toBe(768 - 640 + 10);
    rerender(page(null));
    expect(foot()).toBe(0);
  });

  it('counts from where the drawer a box is in comes to rest', () => {
    const drawer = { top: 56, left: 632, width: 384 };
    render(page(<Box top={500} left={0} width={384} drawer={drawer} />));
    expect(foot()).toBe(768 - 556 + 10);
  });

  it('leaves the question its room over a box as tall as the window', () => {
    render(page(<Box top={40} left={0} width={1024} />));
    expect(foot()).toBe(768 - 220);
  });

  it('follows the window as it changes its size', () => {
    render(page(<Box top={640} left={0} width={1000} />));
    expect(foot()).toBe(768 - 640 + 10);
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1440 });
    act(() => void window.dispatchEvent(new Event('resize')));
    expect(foot()).toBe(0);
  });
});
