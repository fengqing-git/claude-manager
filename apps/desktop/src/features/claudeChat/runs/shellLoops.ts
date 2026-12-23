// What the name of a loop stands for, where the line itself says so: `a.ts` and `b.ts` for the `$f`
// of `for f in a.ts b.ts; do cat $f; done`. Any other name stays as it is written.
import type { Piece } from './shellWords';
import { unique } from './unique';

interface Loop {
  words: readonly string[];
  /** Its own piece, and the one that ends it. */
  from: number;
  until: number;
}

/** The loops that do the same for each of the words they are given, by the name they give it. */
export type Loops = ReadonlyMap<string, Loop>;

const NAMES = /\$(?:\{(\w+)\}|(\w+))/g;
/** Loops inside loops: past so many words, nobody reads which they are. */
const MAX_WORDS = 200;
/** They may stand before the first word of a command inside a loop. */
const BEFORE = /^(?:do|then|else|\{)$/;
/** `f=1`, `f++`, `read f`, `for f in`: from here on it stands for something else. */
const SETS = /^(\w+)(?:$|\[|[-+*/%]?=|\+\+|--)/;
/** With one of these inside, what stands there is not done for each of them. */
const CHOOSES = /^(?:if|case|while|until|select|break|continue|exit|return)$/;

const isKnown = (words: readonly string[]) =>
  words.length > 0 &&
  words.length <= MAX_WORDS &&
  words.every((word) => word !== '' && !/[$`]/.test(word));

export function loopsOf(command: string, pieces: readonly Piece[]): Loops {
  const loops = new Map<string, Loop>();
  // `((i++))` counts, and is no piece of the command.
  if (command.includes('((')) return loops;
  const times = new Map<string, number>();
  const open: { name: string; words: readonly string[]; from: number; choices: number }[] = [];
  let choices = 0;
  pieces.forEach(({ words, end }, at) => {
    for (const word of words) {
      const name = SETS.exec(word)?.[1];
      if (name !== undefined) times.set(name, (times.get(name) ?? 0) + 1);
    }
    const [first = '', name = '', link, ...given] = BEFORE.test(words[0] ?? '')
      ? words.slice(1)
      : words;
    const isFor = first === 'for' && link === 'in' && isKnown(given);
    if (first === 'done') {
      const loop = open.pop();
      if (loop?.choices === choices) loops.set(loop.name, { ...loop, until: at });
    }
    if (CHOOSES.test(first) || (first === 'for' && !isFor)) choices += 1;
    if (/^(?:for|while|until|select)$/.test(first)) {
      open.push({ name: isFor ? name : '', words: given, from: at, choices });
    }
    if (end === '&&' || end === '||') choices += 1;
  });
  for (const name of loops.keys()) if (times.get(name) !== 1) loops.delete(name);
  return loops;
}

/** A word of the piece `at`, once for each thing its names stand for there. */
export function spelled(word: string, at: number, loops: Loops): readonly string[] {
  const names = unique([...word.matchAll(NAMES)].map(([, braced, plain]) => braced ?? plain ?? ''));
  let words: readonly string[] = [word];
  for (const name of names) {
    const loop = loops.get(name);
    if (!loop || at <= loop.from || at >= loop.until) return [word];
    if (loop.words.length * words.length > MAX_WORDS) return [word];
    words = words.flatMap((each) =>
      loop.words.map((value) =>
        each.replace(NAMES, (whole, braced, plain) => ((braced ?? plain) === name ? value : whole)),
      ),
    );
  }
  return words.some((each) => each.includes('$')) ? [word] : words;
}
