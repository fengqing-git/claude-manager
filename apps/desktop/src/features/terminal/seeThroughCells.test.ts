import { afterEach, describe, expect, it } from 'vitest';
import { type CellPaint, watchCellBackgrounds } from './seeThroughCells';
import { terminalTheme } from './theme';

const theme = terminalTheme('dark', 'dark');
const paint: CellPaint = { base: [30, 30, 32], backdrop: [70, 66, 70], ratio: 4.5, theme };

function terminalHost(): { host: HTMLElement; rows: HTMLElement } {
  const host = document.createElement('div');
  const rows = document.createElement('div');
  rows.className = 'xterm-rows';
  host.append(rows);
  document.body.append(host);
  return { host, rows };
}

function cell(style: string, className = ''): HTMLSpanElement {
  const span = document.createElement('span');
  span.setAttribute('style', style);
  span.className = className;
  span.textContent = 'x';
  return span;
}

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

afterEach(() => {
  document.body.replaceChildren();
});

describe('watchCellBackgrounds', () => {
  it('lifts a row as xterm draws it, leaving default and inverse cells alone', async () => {
    const { host, rows } = terminalHost();
    const watcher = watchCellBackgrounds(host, paint);
    const row = document.createElement('div');
    rows.append(row);
    const boxed = cell('background-color:#373737;');
    const plain = cell('');
    const inverse = cell('', 'xterm-bg-257');
    const cursor = cell('background-color:#373737;', 'xterm-cursor xterm-cursor-block');
    const quiet = cell('background-color:#373737;color:#a5a5a8;');
    row.replaceChildren(boxed, plain, inverse, cursor, quiet);
    await flush();
    expect(boxed.style.backgroundColor).toMatch(/^rgba\(\d+, \d+, \d+, 0\.1\d*\)$/);
    expect(quiet.style.backgroundColor).toBe(boxed.style.backgroundColor);
    expect(quiet.style.color).not.toBe('rgb(165, 165, 168)');
    expect(plain.style.backgroundColor).toBe('');
    expect(inverse.style.backgroundColor).toBe('');
    expect(cursor.style.backgroundColor).toBe('rgb(55, 55, 55)');
    watcher.stop();
  });

  it('lifts palette backgrounds too', async () => {
    const { host, rows } = terminalHost();
    const watcher = watchCellBackgrounds(host, paint);
    const row = document.createElement('div');
    const grey = cell('', 'xterm-bg-0');
    row.append(grey);
    rows.append(row);
    await flush();
    expect(grey.style.backgroundColor).toMatch(/^rgba\(/);
    watcher.stop();
    expect(grey.style.backgroundColor).toBe('');
  });

  it('never lifts a cell twice, and puts the program’s colors back when it stops', async () => {
    const { host, rows } = terminalHost();
    const row = document.createElement('div');
    const boxed = cell('background-color:#373737;');
    row.append(boxed);
    rows.append(row);
    const first = watchCellBackgrounds(host, paint);
    const lifted = boxed.style.backgroundColor;
    first.stop();
    expect(boxed.style.backgroundColor).toBe('rgb(55, 55, 55)');
    expect(boxed.dataset.programBackground).toBeUndefined();
    const second = watchCellBackgrounds(host, paint);
    expect(boxed.style.backgroundColor).toBe(lifted);
    row.append(cell('color:#ececef;'));
    await flush();
    expect(boxed.style.backgroundColor).toBe(lifted);
    second.stop();
  });
});
