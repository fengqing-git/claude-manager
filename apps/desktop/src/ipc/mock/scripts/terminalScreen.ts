// Test support: what a terminal shows after a scripted program's output, for the few escape
// sequences those programs use. One cell per character, which is all the tests compare.

// biome-ignore lint/suspicious/noControlCharactersInRegex: escape sequences are what it reads
const CSI = /^\x1b\[([?0-9;]*)([A-Za-z])/;
// biome-ignore lint/suspicious/noControlCharactersInRegex: escape sequences are what it reads
const OSC = /^\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)/;

/** The screen's lines, trailing spaces dropped. */
export function renderScreen(output: string): string[] {
  let rows: string[][] = [[]];
  let row = 0;
  let column = 0;
  const line = () => {
    while (rows.length <= row) rows.push([]);
    return rows[row] as string[];
  };
  for (let index = 0; index < output.length; ) {
    const rest = output.slice(index, index + 64);
    const control = CSI.exec(rest);
    if (control) {
      const [whole, parameter = '', final] = control;
      const count = Number.parseInt(parameter, 10) || 1;
      if (final === 'A') row = Math.max(0, row - count);
      else if (final === 'G') column = count - 1;
      else if (final === 'H') {
        row = 0;
        column = 0;
      } else if (final === 'J' && parameter === '2') rows = [[]];
      else if (final === 'J') {
        line().length = column;
        rows.length = row + 1;
      } else if (final === 'K') rows[row] = [];
      index += whole.length;
      continue;
    }
    const link = OSC.exec(rest);
    if (link) {
      index += link[0].length;
      continue;
    }
    const character = String.fromCodePoint(output.codePointAt(index) ?? 0);
    index += character.length;
    if (character === '\r') column = 0;
    else if (character === '\n') row += 1;
    else if (character >= ' ') {
      line()[column] = character;
      column += 1;
    }
  }
  return rows.map((cells) =>
    Array.from(cells, (cell) => cell ?? ' ')
      .join('')
      .trimEnd(),
  );
}
