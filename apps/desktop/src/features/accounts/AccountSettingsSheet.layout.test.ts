import { describe, expect, it } from 'vitest';
import css from './AccountSettingsSheet.module.css?raw';

/** The declarations of the first rule written for exactly `selector`. */
function rule(selector: string): string {
  const start = css.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return css.slice(start, css.indexOf('}', start));
}

describe('the account settings sheet', () => {
  it('keeps the section list and every section in their own cells of the body', () => {
    expect(rule('.tabs')).toContain('display: contents');
    expect(rule('.sidebar')).toContain('grid-row: 1;');
    expect(rule('.sidebar')).toContain('grid-column: 1;');
    expect(rule('.panel')).toContain('grid-row: 1;');
    expect(rule('.panel')).toContain('grid-column: 2;');
  });

  it('lets a section that is leaving give way at once', () => {
    expect(rule('.panel[data-exiting]')).toContain('display: none');
  });
});
