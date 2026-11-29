import type { ITheme } from '@xterm/xterm';
import { type CSSProperties, useMemo } from 'react';
import { terminalTheme } from '@/features/terminal/theme';
import { usePreferences } from '@/ipc/queries';
import { useResolvedTheme } from '@/lib/useResolvedTheme';

const NAMES = [
  'black',
  'red',
  'green',
  'yellow',
  'blue',
  'magenta',
  'cyan',
  'white',
  'brightBlack',
  'brightRed',
  'brightGreen',
  'brightYellow',
  'brightBlue',
  'brightMagenta',
  'brightCyan',
  'brightWhite',
] as const satisfies readonly (keyof ITheme)[];

/** The 16 colours as `--ansi-0` … `--ansi-15`, for the spans of `AnsiText` to take. */
export function paletteVars(theme: ITheme): CSSProperties {
  return Object.fromEntries(
    NAMES.flatMap((name, index) => {
      const colour = theme[name];
      return typeof colour === 'string' ? [[`--ansi-${index}`, colour]] : [];
    }),
  ) as CSSProperties;
}

/**
 * The terminal's own colours in the scheme the chat card shows, which is the terminal's: a red the
 * command wrote reads the same in both views, and keeps the contrast tuned for it.
 */
export function useOutputPalette(): CSSProperties {
  const { data: preferences } = usePreferences();
  const appTheme = useResolvedTheme();
  const theme = terminalTheme(preferences?.terminal.theme ?? 'system', appTheme);
  return useMemo(() => paletteVars(theme), [theme]);
}
