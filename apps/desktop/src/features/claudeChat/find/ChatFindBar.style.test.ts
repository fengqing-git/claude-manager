import { describe, expect, it } from 'vitest';
import box from '@/ui/Field.module.css?raw';
import spinner from '@/ui/Spinner.module.css?raw';
import css from './ChatFindBar.module.css?raw';

/** The declarations of the first rule in `source` written for exactly `selector`. */
function rule(source: string, selector: string): string {
  const start = source.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return source.slice(start, source.indexOf('}', start));
}

/** The last length in pixels that `selector` gives `property`: of four sides, the left one. */
function pixels(source: string, selector: string, property: string): number {
  const value = new RegExp(`\\n\\s*${property}: ([^;]+);`).exec(rule(source, selector))?.[1];
  expect(value, `${selector} ${property}`).toBeDefined();
  return Number(/(\d+)px$/.exec(value ?? '')?.[1]);
}

describe('how the find bar looks', () => {
  it('stands the spinner under the magnifier and its words under the query', () => {
    const lead = pixels(box, '.adornment:first-child', 'padding-inline-start');
    const magnifier = pixels(box, '.adornment svg:global(.lucide)', 'width');
    const query =
      lead + magnifier + pixels(box, '.adornment', 'padding') + pixels(box, '.input', 'padding');
    const start = pixels(css, '.note', 'padding');
    const size = pixels(spinner, '.spinner[data-size="small"]', '--_size');
    const gap = pixels(css, '.note', 'gap') + pixels(css, '.spinner', 'margin-right');
    expect(start + size / 2).toBe(lead + magnifier / 2);
    expect(start + size + gap).toBe(query);
  });

  it('draws no second ring around the query as the keyboard comes back to it', () => {
    expect(rule(css, '.field [data-focus-visible]')).toContain('outline: none;');
  });
});
