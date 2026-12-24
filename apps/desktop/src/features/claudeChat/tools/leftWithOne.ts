// What the exit code 1 says of a command line. What the computer reads for the phone and for a
// conversation opened again goes by the same rule (`cm-chat`, translate/host_command.rs);
// `hostCommand.cases.json` holds both to it.

const words = (list: string) => new Set(list.split(', '));

/** Left with 1, these found nothing or found a difference: an answer, not a failure. */
const LOOKS = words(
  'grep, egrep, fgrep, pgrep, rg, ag, findstr, diff, cmp, test, [, which, git grep, git diff',
);
/** These only set the scene for such a look or show something before it: a 1 is hardly theirs. */
const PASSES = words(
  'cd, pushd, popd, pwd, echo, printf, export, unset, set, source, ., :, true, sleep, date, ls, cat, head, tail, wc, sort, uniq, tee, git log, git show, git status, git branch, git rev-parse, git ls-files',
);
/** Quoted text and escaped letters, in which no operator parts anything, and comments. */
const UNREAD = /'[^']*'|"(?:[^"\\]|\\.)*"|`(?:[^`\\]|\\.)*`|\\.|(^|[\s;&|()])#[^\n]*/gs;
/** The `&` and `|` that only say where an output goes. */
const INTO = />[&|]|&>/g;
/** A command inside another one. */
const INNER = /[$<>]\([^()]*\)/g;
const PARTS = /([^|&;\n]*)([|&;\n]*)/g;

interface Part {
  words: string;
  /** What stands between it and the next one: `|`, `&&` or `||`, anything else. */
  before: 'pipe' | 'list' | 'end';
}

function withoutQuotes(command: string): string {
  let line = command
    .replace(UNREAD, (found, before?: string) => before ?? (found === '\\\n' ? ' ' : 'q'))
    .replace(INTO, '>');
  for (let was = ''; was !== line; ) {
    was = line;
    line = line.replace(INNER, 'q');
  }
  return line;
}

/** Some words without the space and the brackets around them. */
function bare(text: string): string {
  const isAround = (at: number) => /[\s(){}]/.test(text.charAt(at));
  let from = 0;
  let to = text.length;
  while (from < to && isAround(from)) from += 1;
  while (from < to && isAround(to - 1)) to -= 1;
  return text.slice(from, to);
}

function beforeOf(operator: string): Part['before'] {
  if (operator === '|' || operator === '|&') return 'pipe';
  return operator === '&&' || operator === '||' ? 'list' : 'end';
}

function partsOf(line: string): Part[] {
  return [...line.matchAll(PARTS)].flatMap(([, own = '', operator = '']) => {
    const words = bare(own);
    return words ? [{ words, before: beforeOf(operator.trim()) }] : [];
  });
}

/** The program a part runs, by its name alone; of git, with what it is told to do. */
function programOf({ words }: Part): string {
  const all = words.split(/\s+/);
  const from = all.findIndex((word) => !/^\w+=/.test(word));
  const [path = '', ...told] = from < 0 ? [] : all.slice(from);
  const name = path.slice(path.lastIndexOf('/') + 1);
  if (name !== 'git') return name;
  for (let at = 0; at < told.length; at += 1) {
    const word = told[at] ?? '';
    // Each is given one word more.
    if (word === '-C' || word === '-c') at += 1;
    else if (!word.startsWith('-')) return `git ${word}`;
  }
  return name;
}

/** Whether a `set` among the parts turns an option on, by its name or its letter. */
function sets(parts: readonly Part[], option: string, letter?: string): boolean {
  const isOn = (word: string) =>
    word === option || (letter !== undefined && word.startsWith('-') && word.includes(letter));
  return parts.some((part) => {
    const [name, ...told] = part.words.split(/\s+/);
    return name === 'set' && told.some(isOn);
  });
}

/**
 * Where the last thing a command line ran only looks, nothing was found: `done`. `unknown` where
 * a program before that may have left with the 1: then nobody can tell whose it is.
 */
export function leftWithOne(command: string): 'done' | 'failed' | 'unknown' {
  const before = partsOf(withoutQuotes(command));
  const last = before.pop();
  if (!last || !LOOKS.has(programOf(last))) return 'failed';
  const endsAtOnce = sets(before, 'errexit', 'e');
  const endsWithAny = sets(before, 'pipefail');
  for (const part of before.reverse()) {
    if (part.before === 'end' && !endsAtOnce) break;
    const isTheirs = part.before !== 'pipe' || endsWithAny;
    const program = programOf(part);
    if (isTheirs && !LOOKS.has(program) && !PASSES.has(program)) return 'unknown';
  }
  return 'done';
}
