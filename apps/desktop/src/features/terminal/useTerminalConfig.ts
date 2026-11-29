import { useMemo } from 'react';
import { parseHex, terminalSurface } from '@/features/wallpaper/surfaces';
import { hex } from '@/features/wallpaper/tones';
import { useWallpaper } from '@/features/wallpaper/useWallpaper';
import { usePreferences } from '@/ipc/queries';
import { useResolvedTheme } from '@/lib/useResolvedTheme';
import type { TerminalConfig } from './terminalRegistry';
import { FONT_SIZE, seeThroughTheme, terminalBackground, terminalTheme } from './theme';

/**
 * Font, colors, and screen reader support for terminals, from the person's preferences. Over a
 * wallpaper the terminal's own background is a tint as thick as its text needs.
 */
export function useTerminalConfig(): TerminalConfig & { background: string } {
  const { data: preferences } = usePreferences();
  const appTheme = useResolvedTheme();
  const { surfaces } = useWallpaper();
  const fontSize = preferences?.terminal.fontSize ?? FONT_SIZE.default;
  const themeId = preferences?.terminal.theme ?? 'system';
  const screenReader = preferences?.terminal.screenReader ?? false;
  const underCard = surfaces?.underCard;
  return useMemo(() => {
    const theme = terminalTheme(themeId, appTheme);
    const background = terminalBackground(themeId, appTheme);
    const solid = { fontSize, screenReader, theme, background };
    const color = parseHex(background);
    const text = parseHex(theme.foreground ?? '');
    if (!underCard || !color || !text) return solid;
    const { cover, backdrop } = terminalSurface(color, text, underCard);
    return {
      ...solid,
      overWallpaper: true,
      ownBackground: background,
      theme: seeThroughTheme(theme, hex(backdrop)),
      background: `rgb(${color.join(' ')} / ${Math.round(cover * 1000) / 10}%)`,
    };
  }, [fontSize, screenReader, themeId, appTheme, underCard]);
}
