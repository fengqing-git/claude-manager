import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { EDGE, ROOM_ABOVE } from '../model/pile';
import { approval } from '../testing/notices';
import { open } from '../testing/page';

// How high the card is. jsdom lays nothing out, so its parts are given heights here, and all else
// what it has while the card is still on its way from one line to all of it.

const HEAD = 50;
const LINE = 44;
let parts: { body: number; answer: number };

function heightOf({ className }: HTMLElement): number {
  if (/\bbody\b/.test(className)) return parts.body;
  return /\banswer\b/.test(className) ? parts.answer : LINE;
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(HTMLElement.prototype, 'offsetTop', 'get').mockImplementation(() => HEAD);
  vi.spyOn(HTMLElement.prototype, 'offsetHeight', 'get').mockImplementation(function (
    this: HTMLElement,
  ) {
    return heightOf(this);
  });
});
afterEach(() => {
  vi.useRealTimers();
});

describe('the open card', () => {
  it('is as high as all of its parts, however high it stands while they are measured', async () => {
    parts = { body: 250, answer: 60 };
    const { shell } = await open([approval('a')]);
    expect(shell.boxes.at(-1)).toMatchObject([{ height: HEAD + 250 + 60 }]);
  });

  it('is no higher than the window has room for', async () => {
    parts = { body: 2000, answer: 60 };
    const { shell } = await open([approval('a')]);
    const room = window.innerHeight - EDGE - ROOM_ABOVE;
    expect(shell.boxes.at(-1)).toMatchObject([{ y: ROOM_ABOVE, height: room }]);
  });
});
