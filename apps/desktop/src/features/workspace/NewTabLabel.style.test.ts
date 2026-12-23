import { expect, it } from 'vitest';
import css from './NewTabLabel.module.css?raw';

it('reads the folder’s name in the item’s own ink on a highlighted item, quieter elsewhere', () => {
  const rule = (selector: string) => {
    const start = css.indexOf(`\n${selector} {`);
    return start < 0 ? '' : css.slice(start, css.indexOf('}', start));
  };
  expect(rule('.place')).toContain('color: color-mix(in srgb, currentColor 68%, transparent)');
  expect(rule('[data-focused] .place')).toContain('color: inherit');
});
