// Writes oracle/<name>.json for tapes recorded outside these scripts, such as the real CLI's:
// the rows xterm reads at each checkpoint. `node oracle.mjs <name>...`
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { appTerminal, FIXTURES, screenRows, write } from './terminal.mjs';

for (const name of process.argv.slice(2)) {
  const tape = JSON.parse(readFileSync(join(FIXTURES, 'tapes', `${name}.json`), 'utf8'));
  const terminal = appTerminal(tape.cols, tape.rows);
  const checkpoints = [];
  for (const event of tape.events) {
    if (event.o) await write(terminal, new Uint8Array(Buffer.from(event.o, 'base64')));
    else if (event.r) terminal.resize(...event.r);
    else {
      const { cursorX, cursorY } = terminal.buffer.active;
      checkpoints.push({ label: event.c, rows: screenRows(terminal), cursor: [cursorX, cursorY] });
    }
  }
  const seen = checkpoints.map((checkpoint) => JSON.stringify(checkpoint)).join(',\n');
  writeFileSync(join(FIXTURES, 'oracle', `${name}.json`), `{"name":"${name}","checkpoints":[\n${seen}\n]}\n`);
  console.log(`${name}: ${checkpoints.length} checkpoints`);
}
