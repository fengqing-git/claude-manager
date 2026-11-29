import type { ITheme } from '@xterm/xterm';
import type { ResolvedTheme } from '@/lib/useResolvedTheme';

/** Terminal color schemes offered in settings; `system` follows the app's appearance. */
export const TERMINAL_THEMES = ['system', 'light', 'dark'] as const;
export type TerminalThemeId = (typeof TERMINAL_THEMES)[number];

export function isTerminalTheme(value: string): value is TerminalThemeId {
  return (TERMINAL_THEMES as readonly string[]).includes(value);
}

// Palettes tuned so every ANSI color keeps AA contrast on its own background.
const LIGHT: ITheme = {
  background: '#ffffff',
  foreground: '#1d1d1f',
  cursor: '#1d1d1f',
  cursorAccent: '#ffffff',
  selectionBackground: 'rgba(0, 122, 255, 0.22)',
  selectionInactiveBackground: 'rgba(0, 0, 0, 0.08)',
  scrollbarSliderBackground: 'rgba(0, 0, 0, 0.16)',
  scrollbarSliderHoverBackground: 'rgba(0, 0, 0, 0.28)',
  scrollbarSliderActiveBackground: 'rgba(0, 0, 0, 0.36)',
  black: '#1d1d1f',
  red: '#c4281c',
  green: '#1a7a33',
  yellow: '#8a5a00',
  blue: '#0a5fd6',
  magenta: '#9234b8',
  cyan: '#0e7682',
  white: '#8e8e93',
  brightBlack: '#8e8e93',
  brightRed: '#d63a2f',
  brightGreen: '#23873d',
  brightYellow: '#9c6700',
  brightBlue: '#2a72e0',
  brightMagenta: '#a447c9',
  brightCyan: '#16818e',
  brightWhite: '#3a3a3c',
};

const DARK: ITheme = {
  background: '#1e1e20',
  foreground: '#ececef',
  cursor: '#ececef',
  cursorAccent: '#1e1e20',
  selectionBackground: 'rgba(10, 132, 255, 0.36)',
  selectionInactiveBackground: 'rgba(255, 255, 255, 0.12)',
  scrollbarSliderBackground: 'rgba(255, 255, 255, 0.16)',
  scrollbarSliderHoverBackground: 'rgba(255, 255, 255, 0.28)',
  scrollbarSliderActiveBackground: 'rgba(255, 255, 255, 0.36)',
  black: '#5a5a60',
  red: '#ff6961',
  green: '#5fd27c',
  yellow: '#ffd426',
  blue: '#5aa8ff',
  magenta: '#da8fff',
  cyan: '#70d7e6',
  white: '#d1d1d6',
  brightBlack: '#8e8e93',
  brightRed: '#ff7b72',
  brightGreen: '#7ee28f',
  brightYellow: '#ffe066',
  brightBlue: '#7cb9ff',
  brightMagenta: '#e3a6ff',
  brightCyan: '#8ee3ef',
  brightWhite: '#ffffff',
};

export function terminalTheme(id: string, appTheme: ResolvedTheme): ITheme {
  const resolved = id === 'light' || id === 'dark' ? id : appTheme;
  return resolved === 'dark' ? DARK : LIGHT;
}

/** The background a theme paints, so the card around the terminal matches it. */
export function terminalBackground(id: string, appTheme: ResolvedTheme): string {
  return terminalTheme(id, appTheme).background ?? '#ffffff';
}

/**
 * The theme over a wallpaper: its background is see-through, so the card's tint and the picture
 * show, yet names `backdrop`, the worst color behind the text, for xterm's contrast. Inverse
 * text and the cursor's letter keep the theme's own, solid colors.
 */
export function seeThroughTheme(theme: ITheme, backdrop: string): ITheme {
  return { ...theme, background: `${backdrop}00` };
}

export const TERMINAL_FONT_FAMILY =
  'ui-monospace, "SF Mono", SFMono-Regular, Menlo, "PingFang TC", monospace';
export const FONT_SIZE = { min: 8, max: 32, default: 12 } as const;
