import type { ITheme } from '@xterm/xterm';
import { parseHex } from '@/features/wallpaper/surfaces';
import { contrast, legible, type Rgb } from '@/features/wallpaper/tones';

/**
 * What a see-through terminal measures a program's own background colors against: the theme's
 * solid background, which those colors were chosen to stand out from, and the worst color the
 * wallpaper can put behind the text.
 */
export interface CellLook {
  base: Rgb;
  backdrop: Rgb;
  /** The contrast xterm keeps text at; a lifted background must not undo it. */
  ratio: number;
}

/**
 * The least opacity at which some color over `base` paints exactly `color`: the panel a program
 * draws (Claude Code's message boxes, a diff's lines) as a tint relative to the terminal's own
 * background, so a lighter box stays lighter and a green line stays green over any picture.
 */
export function liftAlpha(color: Rgb, base: Rgb): number {
  let alpha = 0;
  for (const index of [0, 1, 2] as const) {
    const delta = color[index] - base[index];
    const room = delta > 0 ? 255 - base[index] : base[index];
    if (delta !== 0) alpha = Math.max(alpha, room === 0 ? 1 : Math.abs(delta) / room);
  }
  return Math.min(1, alpha);
}

function lifted(color: Rgb, base: Rgb, alpha: number): Rgb {
  const channel = (index: 0 | 1 | 2) =>
    Math.min(255, Math.max(0, base[index] + (color[index] - base[index]) / alpha));
  return [channel(0), channel(1), channel(2)];
}

/** Where the lifted color lands over `backdrop`; at full opacity, the color itself. */
function landing(color: Rgb, look: CellLook, alpha: number): Rgb {
  const mix = (index: 0 | 1 | 2) =>
    color[index] + (1 - alpha) * (look.backdrop[index] - look.base[index]);
  return [mix(0), mix(1), mix(2)];
}

function css([red, green, blue]: Rgb, alpha: number): string {
  const round = (value: number) => Math.round(value);
  if (alpha >= 0.999) return `rgb(${round(red)} ${round(green)} ${round(blue)})`;
  return `rgb(${round(red)} ${round(green)} ${round(blue)} / ${Math.round(alpha * 1000) / 1000})`;
}

export interface LiftedCell {
  background: string;
  /** The text's color stepped up where the lighter backing would leave it short; else null. */
  text: Rgb | null;
}

/**
 * A cell over a wallpaper: its background as the relative tint `liftAlpha` finds, so a box keeps
 * one even tint along its row, and its text stepped up as xterm steps text up, to keep `ratio` on
 * the worst pixel. Only where no text color can get there (a mid-grey box) does the tint thicken,
 * up to the program's own color, which xterm has already made the text legible on.
 */
export function liftedCell(color: Rgb, text: Rgb, look: CellLook, ratio = look.ratio): LiftedCell {
  const least = liftAlpha(color, look.base);
  const reads = (alpha: number, ink = text) =>
    contrast(ink, landing(color, look, alpha)) >= ratio - 0.01;
  const background = least === 0 ? 'transparent' : css(lifted(color, look.base, least), least);
  if (reads(least)) return { background, text: null };
  const stepped = legible(text, landing(color, look, least), ratio);
  if (reads(least, stepped)) return { background, text: stepped };
  let low = least;
  let high = 1;
  for (let step = 0; step < 16; step += 1) {
    const middle = (low + high) / 2;
    if (reads(middle)) high = middle;
    else low = middle;
  }
  return { background: css(lifted(color, look.base, high), high), text: null };
}

const ANSI_KEYS = [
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
] as const;
const CUBE_STEPS = [0, 95, 135, 175, 215, 255] as const;

/** Palette color `index` as xterm draws it: the theme's sixteen, then the standard 240. */
export function paletteColor(index: number, theme: ITheme): Rgb | null {
  if (!Number.isInteger(index) || index < 0 || index > 255) return null;
  if (index < 16) return parseHex(theme[ANSI_KEYS[index] as (typeof ANSI_KEYS)[number]] ?? '');
  if (index < 232) {
    const cube = index - 16;
    const step = (value: number) => CUBE_STEPS[value] as number;
    return [step(Math.floor(cube / 36)), step(Math.floor(cube / 6) % 6), step(cube % 6)];
  }
  const grey = 8 + (index - 232) * 10;
  return [grey, grey, grey];
}
