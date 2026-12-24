import { describe, expect, it } from 'vitest';
import css from './ChatImages.module.css?raw';

/** What the rules written for exactly `selector` leave each of its properties at. */
function declared(...selectors: string[]): Map<string, string> {
  const found = new Map<string, string>();
  for (const selector of selectors) {
    const start = css.indexOf(`\n${selector} {`);
    expect(start, selector).toBeGreaterThanOrEqual(0);
    const body = css.slice(css.indexOf('{', start) + 1, css.indexOf('}', start));
    for (const [, name, value] of body.matchAll(/^\s*([\w-]+): ([^;]+);/gm)) {
      found.set(name ?? '', value ?? '');
    }
  }
  return found;
}

const SINGLE = '.images[data-layout="single"]';

describe('the room of a saved image on its way', () => {
  it('is bounded as the image will be, once its proportions are known', () => {
    const image = declared(`${SINGLE} .thumb img`);
    const room = declared(`${SINGLE} .loading`, `${SINGLE} .loading[data-sized]`);
    for (const name of ['width', 'max-width', 'height', 'min-height', 'max-height']) {
      expect(room.get(name), name).toBe(image.get(name));
      expect(room.get(name), name).toBeDefined();
    }
  });

  it('is as it always was while they are not', () => {
    expect(declared(`${SINGLE} .loading`).get('height')).toBe('150px');
  });
});
