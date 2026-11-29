// Writes tapes/ink-redraw-80x24.json and its oracle: each transcribed real-CLI screen under
// history, the terminal resized, then the live area redrawn as Ink's log-update redraws it
// (erase the previous frame's lines from the cursor up, write the new frame at the new width).
// A model of what the real CLI might do on SIGWINCH, not a recording of it.
//
//   XTERM_MODULES=<a node_modules with @xterm/xterm 6.0.0> node ink_redraw.mjs
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { appTerminal, FIXTURES, screenRows, write } from './terminal.mjs';

const [COLS, ROWS] = [80, 24];
const TARGETS = [
  [60, 20],
  [120, 40],
];
const CSI = '\x1b[';
const CLEAR = `${CSI}0m${CSI}H${CSI}2J${CSI}3J`;
const RULE = /^(\s*)─{8,}\s*$/;
const HISTORY = Array.from(
  { length: 12 },
  (_, index) => `● Earlier reply ${index + 1}: words the CLI printed once and never draws again`,
);

const transcribed = JSON.parse(readFileSync(join(FIXTURES, 'tapes/transcribed-80x24.json'), 'utf8'));
const screens = transcribed.events
  .filter((event) => event.expect?.variant === 'top')
  .map((event) => ({ name: event.expect.screen, rows: event.expect.source }));

/** Ink wraps its frame to the width itself; rules span it. */
function frameAt(rows, cols) {
  return rows.flatMap((row) => {
    const rule = RULE.exec(row);
    if (rule) return [`${rule[1]}${'─'.repeat(cols - rule[1].length)}`];
    const characters = [...row];
    if (characters.length <= cols) return [row];
    const pieces = [];
    for (let start = 0; start < characters.length; start += cols) {
      pieces.push(characters.slice(start, start + cols).join(''));
    }
    return pieces;
  });
}

/** `eraseLines(count)` of ansi-escapes, as log-update calls it before each frame. */
const eraseLines = (count) =>
  `${`${CSI}2K${CSI}1A`.repeat(Math.max(0, count - 1))}${CSI}2K${CSI}G`;

const events = [];
const output = (text) => events.push({ o: Buffer.from(text, 'utf8').toString('base64') });
for (const [cols, rows] of TARGETS) {
  for (const screen of screens) {
    // The model dialog is the live area itself; history-only screens get the prompt box below.
    const isDialog = screen.name.startsWith('model dialog');
    const start = isDialog ? 0 : screen.rows.findIndex((row) => /─{8,}/.test(row));
    const history = start > 0 ? screen.rows.slice(0, start) : start < 0 ? screen.rows : [];
    const live = start >= 0 ? screen.rows.slice(start) : ['─'.repeat(COLS), '❯ ', '─'.repeat(COLS), '  ? for shortcuts'];
    events.push({ r: [COLS, ROWS] });
    output(CLEAR);
    const before = frameAt(live, COLS);
    output([...HISTORY, ...history].join('\r\n') + '\r\n' + before.join('\r\n'));
    const label = `${screen.name}: ${COLS}x${ROWS} to ${cols}x${rows}`;
    events.push({ r: [cols, rows] });
    events.push({ c: `${label}, resized`, expect: { beforeRedraw: true } });
    output(eraseLines(before.length) + frameAt(live, cols).join('\r\n'));
    events.push({ c: `${label}, redrawn` });
  }
}

const terminal = appTerminal(COLS, ROWS);
const checkpoints = [];
for (const event of events) {
  if (event.o) await write(terminal, new Uint8Array(Buffer.from(event.o, 'base64')));
  else if (event.r) terminal.resize(...event.r);
  else {
    const { cursorX, cursorY } = terminal.buffer.active;
    checkpoints.push({ label: event.c, rows: screenRows(terminal), cursor: [cursorX, cursorY] });
  }
}
const name = `ink-redraw-${COLS}x${ROWS}`;
const head = JSON.stringify({ name, cols: COLS, rows: ROWS });
const lines = events.map((event) => JSON.stringify(event)).join(',\n');
writeFileSync(join(FIXTURES, 'tapes', `${name}.json`), `${head.slice(0, -1)},"events":[\n${lines}\n]}\n`);
const seen = checkpoints.map((checkpoint) => JSON.stringify(checkpoint)).join(',\n');
writeFileSync(join(FIXTURES, 'oracle', `${name}.json`), `{"name":"${name}","checkpoints":[\n${seen}\n]}\n`);
console.log(`${name}: ${checkpoints.length} checkpoints`);
