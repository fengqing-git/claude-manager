import { describe, expect, it } from 'vitest';
import css from './Toast.module.css?raw';

/** The declarations of the first rule written for exactly `selector`. */
function rule(selector: string): string {
  const start = css.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return css.slice(start, css.indexOf('}', start));
}

describe('the place of the notices', () => {
  it('takes no clicks from what is behind it, but where a notice is in sight', () => {
    expect(rule('.region')).toContain('pointer-events: none');
    expect(rule('.toast')).toContain('pointer-events: auto');
    // One that steps aside for a dialog leaves it all of its buttons.
    expect(rule('.toast[data-aside]')).toContain('pointer-events: none');
  });
});
