import { describe, expect, it } from 'vitest';
import type { Pose } from '../layout/scene';
import labelsCss from './Labels.module.css?raw';
import marksCss from './Marks.module.css?raw';
import { paintAnchor, paintMark, paintTaskMark } from './paint';

/** The declarations of the rule whose selector is exactly `selector`. */
function rule(css: string, selector: string): string {
  const start = css.indexOf(`${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return css.slice(start, css.indexOf('}', start));
}

const pose = (opacity: number, morph = 0): Pose => ({
  x: 10,
  y: 20,
  scale: 1,
  opacity,
  morph,
  edge: 1,
  label: 1,
});

describe('what the pointer can reach on the map', () => {
  it('reaches no mark once it is hidden, however large its target', () => {
    // `visible` follows `visibility`, which a hidden mark sets; `all` would not.
    expect(rule(marksCss, '.hit')).toContain('pointer-events: visible;');
    const mark = document.createElementNS('http://www.w3.org/2000/svg', 'g');
    paintMark(mark, pose(0));
    expect(mark.style.visibility).toBe('hidden');
    expect(mark.style.pointerEvents).toBe('none');
    paintMark(mark, pose(1));
    expect(mark.style.visibility).toBe('');
    expect(mark.style.pointerEvents).toBe('');
  });

  it('reaches no dot behind its pill, and no words faded out', () => {
    const dot = document.createElementNS('http://www.w3.org/2000/svg', 'g');
    paintTaskMark(dot, pose(1, 1));
    expect(dot.style.pointerEvents).toBe('none');
    const anchor = document.createElement('div');
    paintAnchor(anchor, pose(0));
    expect(anchor.style.visibility).toBe('hidden');
  });

  it('lets zoomed-out running labels take no pointer, and hides their faded titles', () => {
    expect(rule(labelsCss, ':global([data-far]) .taskLabel')).toContain('pointer-events: none;');
    expect(labelsCss).toMatch(/:global\(\[data-far\]\) \.taskTitle,[\s\S]*?visibility: hidden;/);
  });
});
