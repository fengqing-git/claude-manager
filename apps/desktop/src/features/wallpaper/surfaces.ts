import type { ResolvedTheme } from '@/lib/useResolvedTheme';
import { coverFor, over, type Rgb, type Tones } from './tones';

/**
 * How thick each layer over the wallpaper must be. Each panel is the least tint that keeps the
 * faintest interface text at AA on the worst pixel of the picture (once dimmed), and never thinner
 * than its own floor, so the layers still read as sidebar, page and card.
 */
export interface PanelSurfaces {
  /** Opacity of the sidebar glass, painted over the whole window. */
  sidebar: number;
  /** Opacity of the page's surface, over the sidebar glass. */
  content: number;
  /** Opacity of a card on the page: the terminal's and the chat's. */
  card: number;
  /** The worst color text on a card could have behind it. */
  underCard: Rgb;
}

export interface TerminalSurface {
  /** Opacity of the terminal's own background over its card. */
  cover: number;
  /** The worst color behind the terminal's text: xterm keeps every color legible against it. */
  backdrop: Rgb;
}

interface Palette {
  /** What the dim mixes into the picture: darker in dark mode, paler in light mode. */
  veil: Rgb;
  sidebar: Rgb;
  content: Rgb;
  card: Rgb;
  /** The faintest text on the panels (`--color-text-tertiary` with a wallpaper). */
  text: Rgb;
  floor: { sidebar: number; content: number; card: number };
}

/** These colors are also in wallpaper.css; a test keeps the two in step. */
export const PALETTES: Record<ResolvedTheme, Palette> = {
  light: {
    veil: [255, 255, 255],
    sidebar: [236, 236, 241],
    content: [247, 247, 249],
    card: [255, 255, 255],
    text: [64, 64, 70],
    floor: { sidebar: 0.22, content: 0.12, card: 0.24 },
  },
  dark: {
    veil: [0, 0, 0],
    sidebar: [36, 36, 41],
    content: [28, 28, 31],
    card: [24, 24, 27],
    text: [212, 212, 218],
    floor: { sidebar: 0.25, content: 0.1, card: 0.2 },
  },
};

/** A tint laid over whatever is beneath it. */
export interface Tint {
  color: Rgb;
  alpha: number;
}

/**
 * The tints of the blocks inside a card (wallpaper.css's `--color-surface-inset`, the chat's code,
 * output and quoted blocks) and of the frost on the message box and the cards that ask for an
 * answer (`--wallpaper-frost`). A test keeps the CSS in step and their text at AA.
 */
export const INSET: Record<ResolvedTheme, Tint> = {
  light: { color: [0, 0, 0], alpha: 0.04 },
  dark: { color: [255, 255, 255], alpha: 0.055 },
};
export const FROST: Record<ResolvedTheme, Tint> = {
  light: { color: [255, 255, 255], alpha: 0.74 },
  dark: { color: [44, 44, 48], alpha: 0.72 },
};

/** AA for body text, with room for the coarse measure of the picture. */
export const TEXT_RATIO = 4.8;
/** The terminal's own text reads at AAA; xterm lifts the other colors to AA. */
export const TERMINAL_RATIO = 7;
/** Even over a calm picture, the terminal keeps some of its own color. */
const TERMINAL_FLOOR = 0.24;

/** The picture's worst pixel for text once the dim is mixed in. */
export function worstPixel(theme: ResolvedTheme, dim: number, tones: Tones): Rgb {
  const worst = theme === 'dark' ? tones.brightest : tones.darkest;
  return over(PALETTES[theme].veil, Math.min(1, Math.max(0, dim / 100)), worst);
}

export function panelSurfaces(theme: ResolvedTheme, dim: number, tones: Tones): PanelSurfaces {
  const palette = PALETTES[theme];
  const picture = worstPixel(theme, dim, tones);
  const sidebar = Math.max(
    palette.floor.sidebar,
    coverFor(palette.text, palette.sidebar, picture, TEXT_RATIO),
  );
  const underSidebar = over(palette.sidebar, sidebar, picture);
  const content = Math.max(
    palette.floor.content,
    coverFor(palette.text, palette.content, underSidebar, TEXT_RATIO),
  );
  const underContent = over(palette.content, content, underSidebar);
  const card = palette.floor.card;
  return { sidebar, content, card, underCard: over(palette.card, card, underContent) };
}

/** The terminal's background over its card, from the terminal's own colors. */
export function terminalSurface(background: Rgb, foreground: Rgb, underCard: Rgb): TerminalSurface {
  const cover = Math.max(
    TERMINAL_FLOOR,
    coverFor(foreground, background, underCard, TERMINAL_RATIO),
  );
  return { cover, backdrop: over(background, cover, underCard) };
}

/** `#rgb`, `#rrggbb` or `#rrggbbaa` as an sRGB color; anything else as null. */
export function parseHex(color: string): Rgb | null {
  const digits = /^#([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(color.trim())?.[1];
  if (!digits) return null;
  const full = digits.length === 3 ? digits.replace(/./g, '$&$&') : digits.slice(0, 6);
  const channel = (at: number) => Number.parseInt(full.slice(at, at + 2), 16);
  return [channel(0), channel(2), channel(4)];
}
