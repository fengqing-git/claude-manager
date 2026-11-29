import type { ITheme } from '@xterm/xterm';
import { TERMINAL_FONT_FAMILY } from '@/features/terminal/theme';
import { parseHex } from '@/features/wallpaper/surfaces';
import { hex, legible } from '@/features/wallpaper/tones';
import styles from './TerminalPreview.module.css';

/** The contrast the terminal keeps every color at over a wallpaper (`minimumContrast`). */
const OVER_WALLPAPER_RATIO = 4.5;

/**
 * A few lines in the chosen colors and size. The text is sample program output, like a
 * terminal shows, so it is not translated. Over a wallpaper it is see-through as the terminal
 * is: `background` is the terminal's tint, and colors step up against `backdrop`, the worst color
 * behind them, as xterm steps them up.
 */
export function TerminalPreview({
  theme,
  fontSize,
  label,
  background = theme.background,
  backdrop,
}: {
  theme: ITheme;
  fontSize: number;
  label: string;
  background?: string;
  backdrop?: string;
}) {
  const behind = parseHex(backdrop ?? '');
  const readable = (color: string | undefined) => {
    const text = parseHex(color ?? '');
    return text && behind ? hex(legible(text, behind, OVER_WALLPAPER_RATIO)) : color;
  };
  const line = (color: string | undefined, text: string) => (
    <span style={{ color: readable(color) }}>{text}</span>
  );
  return (
    <figure
      className={styles.preview}
      aria-label={label}
      style={{
        background,
        color: theme.foreground,
        fontFamily: TERMINAL_FONT_FAMILY,
        fontSize,
      }}
    >
      <div>
        {line(theme.green, 'zoe@claude1')}
        {line(theme.foreground, ':')}
        {line(theme.blue, '~/Developer/app')}
        {line(theme.foreground, '$ claude')}
      </div>
      <div>
        {line('#d77757', '✻ ')}
        {line(theme.foreground, 'Welcome to Claude Code!')}
      </div>
      <div>
        {line(theme.green, '+ fixed the login message ')}
        {line(theme.red, '- removed the old one')}
      </div>
      <div>{line(theme.brightBlack, '? for shortcuts')}</div>
    </figure>
  );
}
