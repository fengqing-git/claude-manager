import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import searchCss from './catalog/CatalogSearch.module.css?raw';
import { StorePage } from './StorePage';
import css from './StorePage.module.css?raw';

/** The declarations of the first rule written for exactly `selector` in `source`. */
function rule(source: string, selector: string): string {
  const start = source.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return source.slice(start, source.indexOf('}', start));
}

/** The least and the most width the search field gets. */
function searchWidths(): [number, number] {
  const track = /grid-template-columns: minmax\((\d+)px, (\d+)px\) max-content;/;
  const found = track.exec(rule(css, '.actions'));
  expect(found).not.toBeNull();
  return [Number(found?.[1]), Number(found?.[2])];
}

describe('the store’s header in a narrow window', () => {
  it('is told apart by its two ends: the title and its count, then the search and the tabs', async () => {
    const { unmount } = renderWithProviders(<StorePage />, {
      route: '/store',
      path: '/store?tab=installed',
    });
    const count = await screen.findByText('已安裝 5 個');
    const title = screen.getByRole('heading', { level: 1, name: '應用商店' });
    const header = title.closest('header');
    expect(header).toHaveClass('storeHeader');
    expect(header?.children).toHaveLength(2);
    expect(header?.firstElementChild).toContainElement(title);
    expect(header?.firstElementChild).toContainElement(count);
    const tabs = screen.getByRole('radiogroup', { name: '應用商店' });
    expect(header?.lastElementChild).toContainElement(screen.getByRole('searchbox'));
    expect(header?.lastElementChild).toContainElement(tabs);
    unmount();
  });

  it('takes the room from the search first, which keeps enough for a few characters', () => {
    const [least, most] = searchWidths();
    expect(least).toBeGreaterThan(100);
    expect(least).toBeLessThan(most);
    expect(rule(searchCss, '.search')).not.toMatch(/\swidth: /);
    // It starts at its least and grows, so nothing is cut beside a field that could still give way.
    const trailing = rule(css, '.storeHeader > :last-child');
    expect(trailing).toContain('flex: 1;');
    // No wider than what is in it: the empty room beside it drags the window.
    expect(trailing).toContain('max-width: max-content;');
  });

  it('then drops the count whole, so the title is the last to be cut', () => {
    const leading = rule(css, '.storeHeader > :first-child');
    for (const part of [
      'flex-wrap: wrap;',
      'align-content: flex-start;',
      'height: var(--leading-page-title);',
      'overflow: clip;',
    ]) {
      expect(leading).toContain(part);
    }
  });

  it('hides the keys that lead to the search before its own words are cut', () => {
    const [least, most] = searchWidths();
    const hidden = [...searchCss.matchAll(/@container catalog-search \(width < (\d+)px\)/g)];
    const [keys = 0, spelledOut = 0] = hidden.map(([, width]) => Number(width));
    expect(keys).toBeGreaterThan(least);
    expect(spelledOut).toBeGreaterThan(keys);
    expect(spelledOut).toBeLessThan(most);
  });
});
