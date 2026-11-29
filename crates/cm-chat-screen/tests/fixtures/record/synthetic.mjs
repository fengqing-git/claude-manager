// Writes tests/fixtures/synthetic: the scripted session with one resize put in after each of its
// steps, at several sizes, and what xterm reads at every checkpoint after it. The mock CLI hears
// of each resize as it would of SIGWINCH and redraws what it redraws (its box, when idle), then
// the session goes on for `HORIZON` more steps at the new size.
//
//   XTERM_MODULES=<a node_modules with @xterm/xterm 6.0.0> node synthetic.mjs
//
// Each file holds the whole session at one size, then the cases of each resize: play the
// session's first `after` events, then the case's own. Outputs and the rows xterm read are kept
// once each, in `chunks` and `rows_seen`; checkpoints in the session carry no rows. A case's
// checkpoint gives xterm's rows down to its last row of text, `-n` standing for n rows unchanged
// since the case's checkpoint before.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { MockSession, STEPS, Tape } from './session.mjs';
import { appTerminal, FIXTURES, loadMock, screenRows, write } from './terminal.mjs';

const HORIZON = 2;
/** Each base size with the sizes it is resized to, and whether a nudge of one row and back follows. */
const PLAN = [
  [[80, 24], [[[60, 20], false], [[120, 40], false], [[80, 30], false], [[60, 20], true]]],
  [[120, 40], [[[80, 24], false], [[160, 40], false]]],
  [[200, 50], [[[120, 30], false]]],
];

const mock = await loadMock();

function play(cols, rows, until, resize) {
  const tape = new Tape(`session-${cols}x${rows}`, cols, rows);
  const session = new MockSession(mock, tape);
  let after = null;
  STEPS.forEach((step, index) => {
    if (index > until + HORIZON) return;
    step(session);
    if (index === until && resize) {
      after = tape.events.length;
      resize(session);
    }
  });
  return { tape, after };
}

async function xtermRows(tape, from) {
  const terminal = appTerminal(tape.cols, tape.rows);
  const seen = [];
  for (const [index, event] of tape.events.entries()) {
    if (event.o) await write(terminal, new Uint8Array(event.o));
    else if (event.r) terminal.resize(...event.r);
    else if (index >= from) seen.push(screenRows(terminal));
  }
  terminal.dispose();
  return seen;
}

const sameEvent = (one, other) =>
  one.o && other.o ? Buffer.compare(one.o, other.o) === 0 : JSON.stringify(one) === JSON.stringify(other);

/** One file per base size: the whole session there, then each resize's cases from it. */
async function record([cols, rows], targets) {
  const chunks = new Map();
  const rowTable = new Map();
  const intern = (table, value) => {
    if (!table.has(value)) table.set(value, table.size);
    return table.get(value);
  };
  let previous = [];
  /** A row's index, or `-n` for the next n rows unchanged since the case's last checkpoint. */
  const rowsOf = (screen) => {
    const rowsNow = screen.slice(0, screen.findLastIndex((row) => row.trim() !== '') + 1);
    const indices = rowsNow.map((row) => intern(rowTable, row));
    const encoded = [];
    indices.forEach((index, at) => {
      if (previous[at] !== index) encoded.push(index);
      else if (encoded.at(-1) < 0) encoded[encoded.length - 1] -= 1;
      else encoded.push(-1);
    });
    previous = indices;
    return encoded;
  };
  const encode = (event, screen) => {
    if (event.o) return { o: intern(chunks, event.o.toString('base64')) };
    if (event.r) return event;
    if (!screen) return { c: event.c };
    return { c: event.c, x: rowsOf(screen), ...(event.expect?.beforeRedraw ? { b: true } : {}) };
  };
  const { tape: whole } = play(cols, rows, STEPS.length, null);
  const committed = join(FIXTURES, 'tapes', `session-${cols}x${rows}.json`);
  if (existsSync(committed)) {
    const { events } = JSON.parse(readFileSync(committed, 'utf8'));
    const same = events.length === whole.events.length && events.every((event, index) => {
      const mine = whole.events[index];
      return event.o === undefined ? JSON.stringify(event) === JSON.stringify(mine) : mine.o?.toString('base64') === event.o;
    });
    if (!same) throw new Error(`the mock no longer plays tapes/session-${cols}x${rows}.json`);
  }
  const resizes = [];
  for (const [[toCols, toRows], isNudged] of targets) {
    const cases = [];
    for (let until = 0; until < STEPS.length; until += 1) {
      const { tape, after } = play(cols, rows, until, (session) => {
        session.resize(toCols, toRows, `resize to ${toCols}x${toRows}`);
        if (isNudged) {
          session.resize(toCols, toRows + 1, 'nudge a row taller');
          session.resize(toCols, toRows, 'nudge back');
        }
      });
      tape.events.slice(0, after).forEach((event, index) => {
        if (!sameEvent(event, whole.events[index])) throw new Error(`case ${until} left the session`);
      });
      const screens = await xtermRows(tape, after);
      previous = [];
      let checkpoint = 0;
      const events = tape.events
        .slice(after)
        .map((event) => encode(event, event.c === undefined ? null : screens[checkpoint++]));
      cases.push({ after, events });
    }
    resizes.push({ to: [toCols, toRows], isNudged, cases });
  }
  const session = whole.events.map((event) => encode(event, null));
  const name = `session-${cols}x${rows}`;
  const lines = [
    `{"name":${JSON.stringify(name)},"cols":${cols},"rows":${rows},"horizon":${HORIZON},`,
    `"chunks":${JSON.stringify([...chunks.keys()])},`,
    `"rows_seen":${JSON.stringify([...rowTable.keys()])},`,
    `"session":${JSON.stringify(session)},`,
    `"resizes":[\n${resizes.map((entry) => JSON.stringify(entry)).join(',\n')}\n]}`,
  ];
  writeFileSync(join(FIXTURES, 'synthetic', `${name}.json`), `${lines.join('\n')}\n`);
  return { name, resizes: resizes.length, cases: resizes.length * STEPS.length };
}

mkdirSync(join(FIXTURES, 'synthetic'), { recursive: true });
for (const [from, targets] of PLAN) console.log(await record(from, targets));
