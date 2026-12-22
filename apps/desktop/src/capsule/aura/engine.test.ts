import { describe, expect, it, vi } from 'vitest';
import { AuraEngine, type AuraInputs } from './engine';
import type { AuraLayout } from './motion';

// There is no WebGL here: this draws nowhere.
vi.mock('./renderer', () => ({
  AuraRenderer: {
    create: () => ({ isLost: false, resize: () => {}, clear: () => {}, draw: () => {} }),
  },
}));

const PILL: AuraLayout = {
  session: 's1',
  box: { x: 100, y: 216, width: 320, height: 48, radius: 24 },
  orb: { x: 124, y: 240, radius: 14 },
  wave: null,
};
const POLISHING: AuraInputs = { session: 's1', phase: 'polishing', level: 0, leaving: null };

/** The screen's frames, which come only when the test says so. */
function screenFrames() {
  let asked = new Map<number, FrameRequestCallback>();
  let last = 0;
  let now = 1_000;
  vi.spyOn(window, 'requestAnimationFrame').mockImplementation((draw) => {
    last += 1;
    asked.set(last, draw);
    return last;
  });
  vi.spyOn(window, 'cancelAnimationFrame').mockImplementation((id) => {
    asked.delete(id);
  });
  return {
    isAsked: () => asked.size > 0,
    pass: (count: number) => {
      for (let frame = 0; frame < count; frame += 1) {
        const due = asked;
        asked = new Map();
        now += 1_000 / 60;
        for (const draw of due.values()) draw(now);
      }
    },
  };
}

describe('the aura’s frames', () => {
  it('stop as the shell hides the window, which the page on Windows never hears, and go on with it', () => {
    const frames = screenFrames();
    const engine = new AuraEngine(
      document.createElement('div'),
      document.createElement('canvas'),
      () => {},
    );
    expect(document.visibilityState).toBe('visible');
    engine.setInput(POLISHING);
    engine.setLayout(PILL);
    expect(frames.isAsked()).toBe(false);

    engine.setShown(true);
    frames.pass(120);
    expect(frames.isAsked()).toBe(true);

    engine.setShown(false);
    expect(frames.isAsked()).toBe(false);
    engine.setInput({ ...POLISHING, phase: 'recording', level: 0.8 });
    engine.setLayout(PILL);
    expect(frames.isAsked()).toBe(false);

    engine.setShown(true);
    expect(frames.isAsked()).toBe(true);
    engine.dispose();
    expect(frames.isAsked()).toBe(false);
  });
});
