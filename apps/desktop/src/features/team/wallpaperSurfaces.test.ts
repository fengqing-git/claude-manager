import { describe, expect, it } from 'vitest';
import teamsThemeCss from '@/features/teams/teamsTheme.css?raw';
import wallpaperCss from '@/features/wallpaper/wallpaper.css?raw';
import tokensCss from '@/ui/tokens.css?raw';
import facesCss from './orders/EligibleFaces.module.css?raw';

/** Every stylesheet of the 協作 page, its team settings and the views it shares with chats. */
const SHEETS = Object.fromEntries(
  Object.entries({
    ...import.meta.glob<string>('./**/*.module.css', {
      query: '?raw',
      import: 'default',
      eager: true,
    }),
    ...import.meta.glob<string>('../teams/**/*.module.css', {
      query: '?raw',
      import: 'default',
      eager: true,
    }),
  }).map(([path, text]) => [path.replace(/^\.\.\//, '').replace(/^\.\//, 'team/'), text]),
);

/** Colors that stay solid over a wallpaper. */
const SOLID = /^var\(--(color-surface|color-surface-raised|color-surface-muted|cc-bg-app)\)/;

/**
 * Solid on purpose: the tab thumb is a control, and the avatar picker's marks sit in a sheet,
 * not on the page.
 */
const KEPT = new Set([
  'teams/header/TeamTabs.module.css',
  'teams/settings/editor/AvatarPicker.module.css',
]);

/** The declarations of the rule whose selector is exactly `selector`. */
function rule(css: string, selector: string): string {
  const start = css.indexOf(`${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return css.slice(start, css.indexOf('}', start));
}

/** What lies over the page: sheets, popovers, menus and the carried chip, by their own rule. */
const OVERLAYS: readonly (readonly [path: string, selector: string])[] = [
  ['teams/sheets/SlideOver.module.css', '.panel'],
  ['teams/teamfile/TeamFile.module.css', '.sheet'],
  ['teams/lineup/MemberPopover.module.css', '.popover'],
  ['teams/lineup/PlainMenu.module.css', '.popover'],
  ['teams/lineup/Dock.module.css', '.ghostChip'],
  ['teams/learning/MatrixEditor.module.css', '.sheet.sheet[data-size]'],
];

/** The declarations of `selector`'s own rule: alone at a line's start, not one of a list. */
function ownRule(css: string, selector: string): string {
  const own = [...css.matchAll(/^([^\n]*) \{$/gm)].find((match) => {
    if (match[1] !== selector) return false;
    const before = css.slice(0, match.index).trimEnd();
    return !before.endsWith(',');
  });
  expect(own, selector).toBeDefined();
  const start = own?.index ?? 0;
  return css.slice(start, css.indexOf('}', start));
}

describe('the 協作 page over a wallpaper', () => {
  it('paints no pane, block or mark in a solid surface color', () => {
    expect(Object.keys(SHEETS).length).toBeGreaterThan(20);
    const solid = Object.entries(SHEETS)
      .filter(([path]) => !KEPT.has(path))
      .flatMap(([path, css]) =>
        [...css.matchAll(/background(?:-color)?:\s*([^;]+);/g)]
          .map((match) => match[1]?.trim() ?? '')
          .filter((value) => SOLID.test(value))
          .map((value) => `${path}: ${value}`),
      );
    expect(solid).toEqual([]);
  });

  it('lets the card show through a mark set into it, and only over a wallpaper', () => {
    expect(tokensCss).toMatch(/--color-surface-ground: var\(--color-surface\);/);
    const block = wallpaperCss.slice(wallpaperCss.indexOf(':root[data-wallpaper] {'));
    expect(block.slice(0, block.indexOf('\n}'))).toMatch(/--color-surface-ground: transparent;/);
  });

  it('draws no solid ring around faces', () => {
    expect(rule(facesCss, ':root[data-wallpaper] .face')).toContain('box-shadow: none;');
  });

  it('lays every overlay on the overlay material, never on a page pane a wallpaper clears', () => {
    expect(teamsThemeCss).toContain('--teams-overlay: var(--color-surface-overlay);');
    expect(teamsThemeCss).toContain('--teams-overlay-blur: var(--blur-overlay);');
    // Where no blur is drawn behind it, the solid raised surface instead.
    const fallback = teamsThemeCss.slice(teamsThemeCss.indexOf('@supports not'));
    expect(fallback).toContain('--teams-overlay: var(--color-surface-raised);');
    for (const [path, selector] of OVERLAYS) {
      const css = SHEETS[path] ?? '';
      const declared = ownRule(css, selector);
      const surface = declared.includes('background: var(--_pop)')
        ? declared.match(/--_pop:\s*([^;]+);/)?.[1]
        : declared.match(/background:\s*([^;]+);/)?.[1];
      expect(surface, `${path} ${selector}`).toBe('var(--teams-overlay)');
      expect(declared, `${path} ${selector}`).toContain(
        'backdrop-filter: var(--teams-overlay-blur);',
      );
      expect(declared, `${path} ${selector}`).not.toMatch(/teams-pane|color-surface-pane/);
    }
  });
});
