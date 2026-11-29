import { describe, expect, it } from 'vitest';
import type { Pose } from '../layout/scene';
import { cameraPose, fitView, MIN_ZOOM, zoomAbout } from './camera';
import { type Clock, MotionField } from './MotionField';
import { springAt } from './spring';

/** A clock the test turns by hand: each frame is 16 ms. */
function manualClock() {
  let time = 0;
  let pending: ((time: number) => void) | null = null;
  const clock: Clock = {
    now: () => time,
    request: (callback) => {
      pending = callback;
      return 1;
    },
    cancel: () => {
      pending = null;
    },
  };
  return {
    clock,
    step(frames = 1) {
      for (let index = 0; index < frames && pending; index += 1) {
        time += 16;
        const callback = pending;
        pending = null;
        callback(time);
      }
    },
    get isWaiting() {
      return pending !== null;
    },
  };
}

const at = (x: number, y = 0): Pose => ({
  x,
  y,
  scale: 1,
  opacity: 1,
  morph: 0,
  edge: 1,
  label: 1,
});

describe('the map motion', () => {
  it('eases without overshooting and comes to rest in about half a second', () => {
    let previous = 0;
    for (let ms = 0; ms <= 600; ms += 16) {
      const { value } = springAt(0, 0, 100, ms / 1000);
      expect(value).toBeGreaterThanOrEqual(previous - 1e-9);
      expect(value).toBeLessThanOrEqual(100);
      previous = value;
    }
    expect(springAt(0, 0, 100, 0.6).value).toBeGreaterThan(99.5);
  });

  it('runs the frame loop only while something moves', () => {
    const time = manualClock();
    const field = new MotionField(time.clock);
    const painted: number[] = [];
    field.setPoses(new Map([['a', at(0)]]));
    field.paint('a', (pose) => painted.push(pose.x));
    expect(time.isWaiting).toBe(false);
    field.setPoses(new Map([['a', at(100)]]));
    expect(time.isWaiting).toBe(true);
    time.step(200);
    expect(time.isWaiting).toBe(false);
    expect(field.pose('a')?.x).toBe(100);
    expect(field.frames).toBeLessThan(60);
    expect(painted.at(-1)).toBe(100);
  });

  it('puts everything in place at once while nobody looks, or with reduced motion', () => {
    const time = manualClock();
    const field = new MotionField(time.clock);
    field.setPoses(new Map([['a', at(0)]]));
    field.setPoses(new Map([['a', at(100)]]));
    time.step(3);
    field.setUnseen(true);
    expect(time.isWaiting).toBe(false);
    expect(field.pose('a')?.x).toBe(100);
    field.setPoses(new Map([['a', at(-50)]]));
    expect(time.isWaiting).toBe(false);
    expect(field.pose('a')?.x).toBe(-50);
    field.setUnseen(false);
    field.setCalm(true);
    field.setPoses(new Map([['a', at(20)]]));
    expect(time.isWaiting).toBe(false);
    expect(field.pose('a')?.x).toBe(20);
  });

  it('tells frame listeners when only the view moved, and paints only what it eases', () => {
    const time = manualClock();
    const field = new MotionField(time.clock, 'view');
    const changes: boolean[] = [];
    let nodePaints = 0;
    field.setPoses(new Map([['a', at(0)]]), { keep: (key) => key === 'view' });
    field.paint('a', () => {
      nodePaints += 1;
    });
    field.onFrame((change) => changes.push(change.nodes));
    field.jump('view', at(0));
    const paintsBefore = nodePaints;
    field.ease('view', at(200));
    time.step(100);
    expect(nodePaints).toBe(paintsBefore);
    expect(changes.every((nodes) => nodes === false)).toBe(true);
    field.setPoses(new Map([['a', at(50)]]), { keep: (key) => key === 'view' });
    expect(changes.at(-1)).toBe(true);
  });

  it('starts new things from where they come from', () => {
    const time = manualClock();
    const field = new MotionField(time.clock);
    field.setPoses(new Map([['a', at(100, 50)]]), { origin: () => ({ ...at(0), opacity: 0 }) });
    expect(field.pose('a')?.x).toBe(0);
    time.step(100);
    expect(field.pose('a')).toEqual(at(100, 50));
  });
});

describe('the map view', () => {
  it('fits a box within the insets, never past life size', () => {
    const view = fitView(
      { left: -100, top: -50, right: 100, bottom: 50 },
      { width: 1000, height: 600 },
      { top: 0, right: 0, bottom: 0, left: 0 },
    );
    expect(view.scale).toBe(1);
    expect([view.x, view.y]).toEqual([500, 300]);
  });

  it('always fits the whole map, while an opened goal stays readable from its top', () => {
    const wide = { left: -1500, top: -500, right: 1500, bottom: 500 };
    const viewport = { width: 800, height: 400 };
    const insets = { top: 60, right: 28, bottom: 60, left: 28 };
    const whole = fitView(wide, viewport, insets);
    expect(whole.scale).toBeCloseTo((800 - 56) / 3000);
    // Nothing of it lies under the controls along the edges.
    expect(whole.x + wide.left * whole.scale).toBeGreaterThanOrEqual(28 - 1e-9);
    expect(whole.y + wide.top * whole.scale).toBeGreaterThanOrEqual(60 - 1e-9);
    expect(fitView({ left: 0, top: 0, right: 1e5, bottom: 1 }, viewport, insets).scale).toBe(
      MIN_ZOOM,
    );
    const column = fitView({ left: 0, top: 0, right: 200, bottom: 4000 }, viewport, insets, true);
    expect(column.y).toBe(60);
    expect(column.scale).toBeGreaterThanOrEqual(0.6);
  });

  it('zooms about the pointer, which stays put', () => {
    const view = zoomAbout(cameraPose(10, 20, 1), 2, { x: 110, y: 120 });
    expect(view.scale).toBe(2);
    // The world point under the pointer, before and after.
    expect((110 - view.x) / view.scale).toBeCloseTo(100);
    expect((120 - view.y) / view.scale).toBeCloseTo(100);
  });
});
