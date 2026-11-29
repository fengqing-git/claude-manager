import { parseHex } from '@/features/wallpaper/surfaces';
import { type CellPaint, watchCellBackgrounds } from './seeThroughCells';
import type { Entry } from './terminalEntries';
import { minimumContrast } from './terminalOptions';
import type { TerminalConfig } from './terminalRegistry';

function cellPaint(config: TerminalConfig): CellPaint | null {
  const base = parseHex(config.ownBackground ?? '');
  const backdrop = parseHex(config.theme.background ?? '');
  if (!config.overWallpaper || !base || !backdrop) return null;
  return { base, backdrop, ratio: minimumContrast(config), theme: config.theme };
}

function sameLook(one: CellPaint, other: CellPaint): boolean {
  return (
    one.theme === other.theme && one.ratio === other.ratio && one.base.join() === other.base.join()
  );
}

/** Starts, updates or stops lifting cell backgrounds as the wallpaper comes and goes. */
export function syncCells(entry: Entry, config: TerminalConfig): void {
  const paint = cellPaint(config);
  if (!paint) {
    entry.cells?.stop();
    entry.cells = null;
    return;
  }
  if (!entry.cells) {
    entry.cells = watchCellBackgrounds(entry.element, paint);
    return;
  }
  if (sameLook(entry.cells.paint(), paint)) return;
  entry.cells.update(paint);
  entry.terminal.refresh(0, entry.terminal.rows - 1);
}
