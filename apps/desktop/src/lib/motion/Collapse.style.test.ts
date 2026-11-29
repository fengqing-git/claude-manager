import { describe, expect, it } from 'vitest';
import css from './Collapse.module.css?raw';

/** The declarations of the first rule written for exactly `selector`. */
function rule(selector: string): string {
  const start = css.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return css.slice(start, css.indexOf('}', start));
}

describe('a folding block', () => {
  it('keeps its one column as wide as itself, so long text inside truncates instead of widening it', () => {
    expect(rule('.collapse')).toContain('grid-template-columns: minmax(0, 1fr);');
  });
});
