// What the names in a line stand for, where the line itself says so: `a.ts` and `b.ts` for the `$f`
// of `for f in a.ts b.ts; do cat $f; done`, `a.ts` for that of `f=a.ts; cat $f`. What it leaves
// open, which files or how many, is a `*`.
import type { Piece } from './shellWords';
import { unique } from './unique';

/** Each of these, between the piece that says so and the one that ends it. */
interface Told {
  words: readonly string[];
  from: number;
  until: number;
}

/** Else it is the same thing all through the line, or one thing after another. */
type Meaning = Told | 'one' | 'many';
/** Of the names a line gives a value; any other is the shell's own, or no name at all. */
export type Names = ReadonlyMap<string, Meaning>;

const NAMES = /\$(?:\{(\w+)\}|(\w+))/g;
/** Also a part of what a name stands for, as `${f%.ts}`, and what has none: `$(…)`, `$((i+1))`. */
const OPEN = /\$(?:\{[!#]?(\w+|@)(?:[^\w{}][^{}]*)?\}|(\w+|@)|\(…\)|\(\([^()]*\)\))/g;
/** Loops inside loops: past so many words, nobody reads which they are. */
const MAX_WORDS = 200;
/** No file's name is made of more of them. */
const MAX_NAMES = 20;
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

/** The names inside `((i++))`, which counts and is no piece of the command. */
const counted = (command: string) =>
  command
    .split('((')
    .slice(1)
    .flatMap((rest) => rest.split('))', 1)[0]?.match(/[a-z_]\w*/gi) ?? []);

export function namesOf(command: string, pieces: readonly Piece[]): Names {
  const known = new Map<string, Told | 'one'>();
  const times = new Map<string, number>();
  const open: { name: string; words: readonly string[]; from: number; choices: number }[] = [];
  let choices = 0;
  pieces.forEach(({ words, end }, at) => {
    // `F=a.ts` alone, not before a command, which is then the only one to know of it.
    const isGiving = words.every((word) => /^\w+=/.test(word));
    for (const word of words) {
      const name = SETS.exec(word)?.[1];
      if (name === undefined) continue;
      times.set(name, (times.get(name) ?? 0) + 1);
      if (open.length > 0 || !word.startsWith(`${name}=`)) continue;
      const value = word.slice(name.length + 1);
      const isTold = isGiving && isKnown([value]) && !/\s/.test(value);
      known.set(name, isTold ? { words: [value], from: at, until: pieces.length } : 'one');
    }
    const [first = '', name = '', link, ...given] = BEFORE.test(words[0] ?? '')
      ? words.slice(1)
      : words;
    const isFor = first === 'for' && link === 'in' && isKnown(given);
    if (first === 'done') {
      const loop = open.pop();
      if (loop?.choices === choices) known.set(loop.name, { ...loop, until: at });
    }
    if (CHOOSES.test(first) || (first === 'for' && !isFor)) choices += 1;
    if (/^(?:for|while|until|select)$/.test(first)) {
      open.push({ name: isFor ? name : '', words: given, from: at, choices });
    }
    if (end === '&&' || end === '||') choices += 1;
  });
  const names = new Map<string, Meaning>();
  for (const [name, count] of times) names.set(name, (count === 1 && known.get(name)) || 'many');
  for (const name of counted(command)) names.set(name, 'many');
  return names;
}

/** With a `*` for what stays open, but for a folder that is one and the same: `$D/a.ts`. */
function leftOpen(word: string, names: Names): string {
  const folder = word.lastIndexOf('/');
  return word.replace(OPEN, (use: string, braced?: string, plain?: string, from = 0) => {
    const name = braced ?? plain;
    const meaning = name === undefined ? 'one' : /^[\d@]/.test(name) ? 'many' : names.get(name);
    const isSame = meaning === 'one' && from + use.length <= folder;
    return meaning === undefined || isSame ? use : '*';
  });
}

/** A word of the piece `at`, once for each thing its names stand for there. */
export function spelled(word: string, at: number, names: Names): readonly string[] {
  const used = [...word.matchAll(NAMES)].map(([, braced, plain]) => braced ?? plain ?? '');
  let words: readonly string[] = [word];
  for (const name of unique(used).slice(0, MAX_NAMES)) {
    const told = names.get(name);
    if (typeof told !== 'object' || at <= told.from || at >= told.until) continue;
    if (told.words.length * words.length > MAX_WORDS) continue;
    words = words.flatMap((each) =>
      told.words.map((value) =>
        each.replace(NAMES, (whole, braced, plain) => ((braced ?? plain) === name ? value : whole)),
      ),
    );
  }
  return words.map((each) => leftOpen(each, names));
}
