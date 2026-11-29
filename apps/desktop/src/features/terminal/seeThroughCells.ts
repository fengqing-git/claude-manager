import type { ITheme } from '@xterm/xterm';
import { parseHex } from '@/features/wallpaper/surfaces';
import type { Rgb } from '@/features/wallpaper/tones';
import { hex } from '@/features/wallpaper/tones';
import { type CellLook, type LiftedCell, liftedCell, paletteColor } from './cellBackgrounds';

/** xterm's class for inverse video on the default colors: kept solid, like the cursor. */
const INVERTED_DEFAULT = 257;
const ROWS_CLASS = 'xterm-rows';

export interface CellPaint extends CellLook {
  theme: ITheme;
}

function parseRgb(value: string): Rgb | null {
  const parts = /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)/.exec(value);
  if (!parts) return parseHex(value);
  return [Number(parts[1]), Number(parts[2]), Number(parts[3])];
}

function paletteIndex(cell: Element, prefix: string): number | null {
  for (const name of cell.classList) {
    if (name.startsWith(prefix)) return Number(name.slice(prefix.length));
  }
  return null;
}

/** The color a cell's text is drawn in: its own, a palette color, or the theme's. */
function textColor(own: string, cell: HTMLElement, paint: CellPaint): Rgb | null {
  if (own) return parseRgb(own);
  const index = paletteIndex(cell, 'xterm-fg-');
  if (index === INVERTED_DEFAULT) return paint.backdrop;
  if (index !== null) return paletteColor(index, paint.theme);
  return parseHex(paint.theme.foreground ?? '');
}

/** The background a program asked for, or null where the terminal's own shows. */
function cellBackground(own: string, cell: HTMLElement, paint: CellPaint): Rgb | null {
  if (own) return parseRgb(own);
  const index = paletteIndex(cell, 'xterm-bg-');
  return index === null || index === INVERTED_DEFAULT ? null : paletteColor(index, paint.theme);
}

/**
 * Lifts the backgrounds programs give cells into tints over the see-through terminal. xterm's
 * DOM renderer paints them solid, so Claude Code's message boxes and a diff's colored lines
 * would stand as slabs over the wallpaper; each row it draws is rewritten as it arrives.
 */
export function watchCellBackgrounds(host: HTMLElement, initial: CellPaint) {
  let paint = initial;
  let cache = new Map<string, LiftedCell>();

  const lift = (cell: HTMLElement) => {
    if (cell.classList.contains('xterm-cursor')) return;
    // The program's own colors, kept so a cell lifted once is never lifted twice.
    const own = cell.dataset.programBackground ?? cell.style.backgroundColor;
    const ownText = cell.dataset.programColor ?? cell.style.color;
    const background = cellBackground(own, cell, paint);
    const text = textColor(ownText, cell, paint);
    if (!background || !text) return;
    cell.dataset.programBackground = own;
    // xterm holds dim text to half the contrast; so does the lift.
    const isDim = cell.classList.contains('xterm-dim');
    const key = `${background.join(',')}|${text.join(',')}|${isDim}`;
    let result = cache.get(key);
    if (!result) {
      result = liftedCell(background, text, paint, isDim ? paint.ratio / 2 : paint.ratio);
      cache.set(key, result);
    }
    cell.style.backgroundColor = result.background;
    if (result.text) {
      cell.dataset.programColor = ownText;
      cell.style.color = hex(result.text);
    }
  };

  const liftRow = (row: Element) => {
    for (const cell of row.children) if (cell instanceof HTMLElement) lift(cell);
  };

  const observer = new MutationObserver((records) => {
    for (const record of records) {
      const target = record.target;
      if (!(target instanceof Element)) continue;
      if (target.parentElement?.classList.contains(ROWS_CLASS)) liftRow(target);
      else if (target.classList.contains(ROWS_CLASS)) {
        for (const row of record.addedNodes) if (row instanceof Element) liftRow(row);
      } else {
        for (const node of record.addedNodes) {
          if (node instanceof Element) node.querySelectorAll(`.${ROWS_CLASS} > *`).forEach(liftRow);
        }
      }
    }
  });
  observer.observe(host, { childList: true, subtree: true });
  host.querySelectorAll(`.${ROWS_CLASS} > *`).forEach(liftRow);

  return {
    paint: () => paint,
    /** New colors; the caller redraws the rows, which lifts them again. */
    update(next: CellPaint) {
      paint = next;
      cache = new Map();
    },
    /** Puts back the program's own colors on the rows still on screen. */
    stop() {
      observer.disconnect();
      host.querySelectorAll<HTMLElement>('[data-program-background]').forEach((cell) => {
        cell.style.backgroundColor = cell.dataset.programBackground ?? '';
        if (cell.dataset.programColor !== undefined) cell.style.color = cell.dataset.programColor;
        delete cell.dataset.programBackground;
        delete cell.dataset.programColor;
      });
    },
  };
}

export type CellWatcher = ReturnType<typeof watchCellBackgrounds>;
