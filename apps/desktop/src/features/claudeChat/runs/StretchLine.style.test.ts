import { describe, expect, it } from 'vitest';
import head from '../tools/RowHead.module.css?raw';
import css from './StretchLine.module.css?raw';

/** The declarations of the first rule written for exactly `selector`. */
function rule(source: string, selector: string): string {
  const start = source.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return source.slice(start, source.indexOf('}', start));
}

describe('the calls of an open line', () => {
  it('are no wider than the conversation, however long a command among them is', () => {
    // A column that takes its width from them would push the whole conversation sideways.
    expect(rule(css, '.calls')).toContain('grid-template-columns: minmax(0, 1fr);');
    for (const part of ['min-width: 0', 'overflow: hidden', 'text-overflow: ellipsis']) {
      expect(rule(head, '.title')).toContain(part);
    }
  });
});
