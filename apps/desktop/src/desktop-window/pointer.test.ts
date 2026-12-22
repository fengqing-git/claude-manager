import { describe, expect, it } from 'vitest';
import { Pointer, type PointerLike, passedPoints, type WheelLike } from './pointer';
import type { InputMessage, Platform } from './protocol';
import type { Hit } from './surfaces';

/** A toplevel with one popup at (100, 50), 200 × 100. */
function target(): { hit: (x: number, y: number) => Hit; height: () => number } {
  return {
    hit: (x, y) =>
      x >= 100 && x < 300 && y >= 50 && y < 150
        ? { id: 2, originX: 100, originY: 50 }
        : { id: 1, originX: 0, originY: 0 },
    height: () => 600,
  };
}

function pointer(platform: Platform = 'macos', topInset = 0) {
  const sent: InputMessage[] = [];
  const captures: string[] = [];
  const instance = new Pointer(
    platform,
    target(),
    { input: (event) => sent.push(event) },
    {
      capture: (id) => captures.push(`capture ${id}`),
      release: (id) => captures.push(`release ${id}`),
    },
    topInset,
  );
  return { pointer: instance, sent, captures };
}

function at(x: number, y: number, buttons = 0, extra: Partial<PointerLike> = {}): PointerLike {
  return {
    clientX: x,
    clientY: y,
    timeStamp: 0,
    buttons,
    button: -1,
    ctrlKey: false,
    metaKey: false,
    isPrimary: true,
    pointerId: 1,
    ...extra,
  };
}

/** `buttons` bits by `button` number. */
const BIT = [1, 4, 2, 8, 16];

function down(
  p: Pointer,
  x: number,
  y: number,
  button = 0,
  others = 0,
  extra: Partial<PointerLike> = {},
) {
  p.update(at(x, y, others | (BIT[button] ?? 0), { button, ...extra }), 'down');
}

function move(p: Pointer, x: number, y: number, buttons = 0, button = -1) {
  p.update(at(x, y, buttons, { button }), 'move');
}

function up(p: Pointer, x: number, y: number, button = 0, others = 0) {
  p.update(at(x, y, others, { button }), 'up');
}

function wheel(deltaY: number, extra: Partial<WheelLike> = {}): WheelLike {
  return { clientX: 10, clientY: 10, timeStamp: 0, deltaX: 0, deltaY, deltaMode: 0, ...extra };
}

function moved(id: number, x: number, y: number, time = 0): InputMessage {
  return { type: 'pointer_motion', id, x, y, time };
}

describe('Pointer', () => {
  it('moves in the coordinates of the surface under it, leaving the one it was over', () => {
    const { pointer: instance, sent } = pointer();
    move(instance, 10, 20);
    move(instance, 150, 60);
    move(instance, 400, 60);
    expect(sent).toEqual([
      moved(1, 10, 20),
      { type: 'pointer_leave', id: 1 },
      moved(2, 50, 10),
      { type: 'pointer_leave', id: 2 },
      moved(1, 400, 60),
    ]);
  });

  it('goes through every point a move passed, each at its own time and on its own surface', () => {
    const { pointer: instance, sent } = pointer('macos', 28);
    const point = (clientX: number, clientY: number, timeStamp: number) => ({
      clientX,
      clientY,
      timeStamp,
    });
    instance.update(at(140, 88, 0, { timeStamp: 1016 }), 'move', [
      point(60, 88, 1004),
      point(90, 20, 1008),
      point(110, 88, 1012),
    ]);
    expect(sent).toEqual([
      moved(1, 60, 60, 1004),
      { type: 'pointer_leave', id: 1 },
      moved(2, 10, 10, 1012),
      moved(2, 40, 10, 1016),
    ]);
  });

  it('takes the points a web view gathered into one event, where it tells them', () => {
    const last = at(3, 3);
    const gathered = [at(1, 1), at(2, 2), last];
    const move = { ...last, getCoalescedEvents: () => gathered } as unknown as PointerEvent;
    expect(passedPoints(move)).toEqual(gathered.slice(0, 2));
    expect(passedPoints({ ...move, getCoalescedEvents: () => [] } as PointerEvent)).toEqual([]);
    expect(passedPoints(last as PointerEvent)).toEqual([]);
  });

  it('keeps a drag on the surface it started on, outside the window too', () => {
    const { pointer: instance, sent, captures } = pointer();
    down(instance, 150, 60);
    move(instance, -30, 900, 1);
    up(instance, -30, 900);
    expect(sent).toEqual([
      moved(2, 50, 10),
      { type: 'pointer_button', id: 2, button: 272, pressed: true },
      moved(2, -130, 850),
      moved(2, -130, 850),
      { type: 'pointer_button', id: 2, button: 272, pressed: false },
      { type: 'pointer_leave', id: 2 },
      moved(1, -30, 900),
    ]);
    expect(captures).toEqual(['capture 1', 'release 1']);
  });

  it('maps buttons to Linux codes, chorded presses included', () => {
    const { pointer: instance, sent } = pointer('windows');
    down(instance, 5, 5, 2);
    move(instance, 5, 5, 2 | 4, 1);
    move(instance, 5, 5, 2 | 4 | 8, 3);
    move(instance, 5, 5, 2 | 4 | 8 | 16, 4);
    move(instance, 5, 5, 4 | 8 | 16, 2);
    up(instance, 5, 5, 1, 0);
    const buttons = sent.flatMap((event) =>
      event.type === 'pointer_button' ? [`${event.pressed ? '+' : '-'}${event.button}`] : [],
    );
    expect(buttons).toEqual(['+273', '+274', '+275', '+276', '-273', '-274', '-275', '-276']);
  });

  it('clicks even when `buttons` says nothing is down, as synthetic clicks do', () => {
    const { pointer: instance, sent } = pointer();
    instance.update(at(5, 5, 0, { button: 0 }), 'down');
    move(instance, 6, 6, 0);
    instance.update(at(6, 6, 0, { button: 0 }), 'up');
    expect(sent.filter((event) => event.type === 'pointer_button')).toEqual([
      { type: 'pointer_button', id: 1, button: 272, pressed: true },
      { type: 'pointer_button', id: 1, button: 272, pressed: false },
    ]);
  });

  it('makes Control-click a right click on a Mac only', () => {
    const mac = pointer('macos');
    down(mac.pointer, 5, 5, 0, 0, { ctrlKey: true });
    up(mac.pointer, 5, 5);
    expect(mac.sent.filter((event) => event.type === 'pointer_button')).toEqual([
      { type: 'pointer_button', id: 1, button: 273, pressed: true },
      { type: 'pointer_button', id: 1, button: 273, pressed: false },
    ]);
    const windows = pointer('windows');
    down(windows.pointer, 5, 5, 0, 0, { ctrlKey: true });
    expect(windows.sent.at(-1)).toMatchObject({ button: 272, pressed: true });
  });

  it('catches up a release it never heard of, as after a native window drag', () => {
    const { pointer: instance, sent } = pointer();
    down(instance, 5, 5);
    move(instance, 400, 300, 0);
    expect(sent.slice(-2)).toEqual([
      moved(1, 400, 300),
      { type: 'pointer_button', id: 1, button: 272, pressed: false },
    ]);
  });

  it('releases a button pressed again without its release in between', () => {
    const { pointer: instance, sent } = pointer();
    instance.update(at(5, 5, 0, { button: 0 }), 'down');
    instance.update(at(5, 5, 0, { button: 0 }), 'down');
    expect(
      sent.filter((event) => event.type === 'pointer_button').map((event) => event.pressed),
    ).toEqual([true, false, true]);
  });

  it('releases every button when the system takes the pointer away', () => {
    const { pointer: instance, sent, captures } = pointer();
    down(instance, 150, 60, 0);
    move(instance, 150, 60, 1 | 2, 2);
    instance.releaseAll();
    expect(sent.slice(-2)).toEqual([
      { type: 'pointer_button', id: 2, button: 272, pressed: false },
      { type: 'pointer_button', id: 2, button: 273, pressed: false },
    ]);
    expect(captures).toEqual(['capture 1', 'release 1']);
  });

  it('forgets a grab on a surface that closed', () => {
    const { pointer: instance, sent } = pointer();
    down(instance, 150, 60);
    instance.forget(2);
    down(instance, 10, 10);
    expect(sent.at(-2)).toEqual(moved(1, 10, 10));
    expect(sent.at(-1)).toEqual({ type: 'pointer_button', id: 1, button: 272, pressed: true });
  });

  it('says when the pointer leaves the window, but not during a drag', () => {
    const { pointer: instance, sent } = pointer();
    down(instance, 5, 5);
    instance.leave();
    up(instance, 5, 5);
    instance.leave();
    expect(sent.at(-1)).toEqual({ type: 'pointer_leave', id: 1 });
    expect(sent.filter((event) => event.type === 'pointer_leave')).toHaveLength(1);
  });

  it('keeps positions and scrolling within what the shell takes', () => {
    const { pointer: instance, sent } = pointer();
    down(instance, 5, 5);
    move(instance, -90_000, 90_000, 1);
    instance.wheel(wheel(1e9, { deltaX: -1e9 }));
    expect(sent.find((event) => event.type === 'pointer_motion' && event.x < 0)).toEqual(
      moved(1, -32_768, 32_768),
    );
    expect(sent.at(-1)).toEqual({
      type: 'scroll',
      id: 1,
      dx: -100_000,
      dy: 100_000,
      discrete: false,
    });
  });

  it('measures from below the title strip', () => {
    const { pointer: instance, sent } = pointer('macos', 28);
    move(instance, 150, 78);
    instance.wheel(wheel(5, { clientX: 150, clientY: 78 }));
    expect(sent).toEqual([
      moved(2, 50, 0),
      moved(2, 50, 0),
      { type: 'scroll', id: 2, dx: 0, dy: 5, discrete: false },
    ]);
  });

  it('gives Linux nothing over the title strip, leaving the surface the pointer was on', () => {
    const { pointer: instance, sent } = pointer('macos', 28);
    move(instance, 10, 40);
    move(instance, 10, 20);
    down(instance, 10, 20);
    up(instance, 10, 20);
    instance.wheel(wheel(5, { clientX: 10, clientY: 3 }));
    expect(sent).toEqual([moved(1, 10, 12), { type: 'pointer_leave', id: 1 }]);
  });

  it('follows the title strip as it comes and goes', () => {
    const { pointer: instance, sent } = pointer('macos', 28);
    move(instance, 10, 40);
    instance.setTopInset(0);
    move(instance, 10, 20);
    instance.setTopInset(28);
    move(instance, 10, 20);
    expect(sent).toEqual([moved(1, 10, 12), moved(1, 10, 20), { type: 'pointer_leave', id: 1 }]);
  });

  it('keeps a drag that crosses the title strip, then leaves', () => {
    const { pointer: instance, sent } = pointer('macos', 28);
    down(instance, 10, 40);
    move(instance, 10, 5, 1);
    up(instance, 10, 5);
    expect(sent.slice(2)).toEqual([
      moved(1, 10, -23),
      moved(1, 10, -23),
      { type: 'pointer_button', id: 1, button: 272, pressed: false },
      { type: 'pointer_leave', id: 1 },
    ]);
  });

  it('ignores a second finger or pen', () => {
    const { pointer: instance, sent } = pointer();
    instance.update(at(5, 5, 1, { isPrimary: false, button: 0 }), 'down');
    expect(sent).toEqual([]);
  });

  it('scrolls trackpad pixels as they come', () => {
    const { pointer: instance, sent } = pointer('macos');
    instance.wheel(wheel(3.5, { deltaX: -1, wheelDeltaY: -120 }));
    expect(sent.at(-1)).toEqual({ type: 'scroll', id: 1, dx: -1, dy: 3.5, discrete: false });
  });

  it('marks a Windows wheel notch as discrete', () => {
    const { pointer: instance, sent } = pointer('windows');
    instance.wheel(wheel(100, { wheelDeltaY: -120, wheelDeltaX: 0 }));
    instance.wheel(wheel(7.5, { wheelDeltaY: -9, wheelDeltaX: 0 }));
    expect(sent.filter((event) => event.type === 'scroll')).toEqual([
      { type: 'scroll', id: 1, dx: 0, dy: 100, discrete: true },
      { type: 'scroll', id: 1, dx: 0, dy: 7.5, discrete: false },
    ]);
  });

  it('turns line and page scrolling into pixels', () => {
    const { pointer: instance, sent } = pointer();
    instance.wheel(wheel(3, { deltaMode: 1 }));
    instance.wheel(wheel(1, { deltaMode: 2 }));
    expect(sent.filter((event) => event.type === 'scroll')).toEqual([
      { type: 'scroll', id: 1, dx: 0, dy: 100, discrete: true },
      { type: 'scroll', id: 1, dx: 0, dy: 600, discrete: true },
    ]);
  });

  it('scrolls the popup under the pointer and drops empty or broken deltas', () => {
    const { pointer: instance, sent } = pointer();
    instance.wheel(wheel(4, { clientX: 150, clientY: 60 }));
    instance.wheel(wheel(0));
    instance.wheel(wheel(Number.NaN));
    expect(sent.filter((event) => event.type === 'scroll')).toEqual([
      { type: 'scroll', id: 2, dx: 0, dy: 4, discrete: false },
    ]);
  });
});
