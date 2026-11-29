import type { ITerminalOptions } from '@xterm/xterm';
import type { TerminalConfig } from './terminalRegistry';
import { TERMINAL_FONT_FAMILY } from './theme';

function prefersMoreContrast(): boolean {
  return (
    typeof window.matchMedia === 'function' && window.matchMedia('(prefers-contrast: more)').matches
  );
}

/**
 * The contrast xterm keeps every color at against the background: AA when the person asks for
 * more contrast, or when a wallpaper shows through and the background is its worst color.
 */
export function minimumContrast(config: TerminalConfig): number {
  return prefersMoreContrast() || config.overWallpaper ? 4.5 : 1;
}

/** How a terminal looks and behaves; the person's preferences fill in size, colors and reader. */
export function terminalOptions(config: TerminalConfig): ITerminalOptions {
  return {
    fontFamily: TERMINAL_FONT_FAMILY,
    fontSize: config.fontSize,
    // Rows as tall as the font's own line, as Terminal.app spaces them: text sits closer
    // together, and rules and boxes join up instead of floating apart.
    lineHeight: 1,
    scrollback: 10_000,
    macOptionIsMeta: true,
    macOptionClickForcesSelection: true,
    allowProposedApi: true,
    // A steady cursor, as Terminal.app draws it by default.
    cursorBlink: false,
    cursorStyle: 'block',
    cursorInactiveStyle: 'outline',
    drawBoldTextInBrightColors: false,
    screenReaderMode: config.screenReader,
    minimumContrastRatio: minimumContrast(config),
    theme: config.theme,
  };
}
