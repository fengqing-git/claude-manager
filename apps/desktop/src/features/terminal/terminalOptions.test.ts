import { describe, expect, it, vi } from 'vitest';
import { minimumContrast, terminalOptions } from './terminalOptions';
import { terminalTheme } from './theme';

const config = { fontSize: 12, theme: terminalTheme('dark', 'dark'), screenReader: false };

describe('terminalOptions', () => {
  it('keeps the theme’s colors as they are on a solid background', () => {
    expect(minimumContrast(config)).toBe(1);
    expect(terminalOptions(config).minimumContrastRatio).toBe(1);
  });

  it('keeps every color at AA over a wallpaper, against the worst color behind the text', () => {
    const over = { ...config, overWallpaper: true };
    expect(minimumContrast(over)).toBe(4.5);
    expect(terminalOptions(over).minimumContrastRatio).toBe(4.5);
  });

  it('keeps every color at AA when the person asks for more contrast', () => {
    vi.spyOn(window, 'matchMedia').mockImplementation(
      (query: string) => ({ matches: query === '(prefers-contrast: more)' }) as MediaQueryList,
    );
    expect(minimumContrast(config)).toBe(4.5);
  });
});
