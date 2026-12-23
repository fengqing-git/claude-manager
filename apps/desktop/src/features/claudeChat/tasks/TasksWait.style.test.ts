import { expect, it } from 'vitest';
import transcript from '../ChatTranscript.module.css?raw';
import mark from '../TabActivityMark.module.css?raw';
import css from './TasksWait.module.css?raw';

/** The declarations of the first rule written for exactly `selector` in `source`. */
function rule(source: string, selector: string): string {
  const start = source.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return source.slice(start, source.indexOf('}', start));
}

/** The pixels a declaration of `property` starts with, or those of its `side` as it lists them. */
function pixels(declarations: string, property: string, side = 0): number {
  const value = new RegExp(`(?:^|[\\s;{])${property}:\\s*([^;]+);`).exec(declarations)?.[1];
  expect(value, property).toBeDefined();
  return Number.parseFloat(value?.split(' ')[side] ?? '');
}

const TOP = 0;
const BOTTOM = 2;

it('moves nothing as it comes and goes: it stands in the space the conversation leaves at its end', () => {
  const column = rule(transcript, '.column');
  const wait = rule(css, '.wait');
  const end = pixels(column, 'gap') + pixels(wait, 'margin', TOP) + pixels(wait, 'height');
  expect(end + pixels(wait, 'margin', BOTTOM)).toBe(0);
  expect(end).toBeLessThanOrEqual(pixels(column, 'padding', BOTTOM));
});

it('is told by its shape, and stands still: only a turn at work moves', () => {
  const dot = rule(mark, '.mark[data-activity="tasks"] .dot');
  const ring = rule(mark, '.mark[data-activity="tasks"] .dot::after');
  expect(ring).toMatch(/border: [\d.]+px solid/);
  // The ring fills the room every mark has, with air between it and the dot.
  const across = pixels(dot, 'width') - 2 * pixels(ring, 'inset');
  expect(across).toBe(pixels(rule(mark, '.mark'), 'width'));
  expect(-pixels(ring, 'inset') - pixels(ring, 'border')).toBeGreaterThan(2);
  expect(dot + ring).not.toContain('animation');
});
