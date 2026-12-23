// The programs a shell line runs, one after another, as far as its words alone tell: what only
// leads to a command (`FOO=1`, `do`, `timeout 30`, `npx`) is taken off it, and a script handed to a
// shell is read as part of the line.
import { type Piece, takeApart } from './shellWords';

export interface Simple {
  /** Its name without the folder it is in. */
  program: string;
  /** The same as the tables of programs spell it: `git` for `Git.exe`. */
  id: string;
  /** What it was given; for a program told by its subcommand, from that one on. */
  words: readonly string[];
  /** What started it, where that says something: `npx`, `uv run`. */
  launcher: string;
  writes: readonly string[];
  input: string | null;
  /** What it starts elsewhere or for each file it finds: `ssh`, `docker exec`, `find -exec`. */
  runs: readonly Simple[];
}

export interface ShellLine {
  simples: readonly Simple[];
  /** The commands inside its words, which run first. */
  inner: readonly Simple[];
}

/** Programs whose next word says what they do. */
export const WITH_SUBCOMMAND = new Set([
  ...['git', 'gh', 'glab', 'cargo', 'pnpm', 'npm', 'yarn', 'bun', 'docker', 'podman', 'kubectl'],
  ...['go', 'just', 'make', 'gmake', 'brew', 'uv', 'pip', 'pip3', 'poetry', 'dotnet', 'swift'],
  ...['terraform', 'tofu', 'helm', 'gem', 'bundle', 'rake', 'composer', 'mvn', 'gradle', 'gradlew'],
  ...['conda', 'apt', 'apt-get', 'dnf', 'yum', 'snap', 'port', 'winget', 'choco', 'scoop'],
  ...['deno', 'rustup', 'flutter', 'dart', 'xcrun', 'adb', 'tmux', 'task', 'mage', 'turbo', 'nx'],
  ...['playwright', 'cypress', 'ruff', 'biome'],
]);

/** They run a program that is installed for the project or fetched for the occasion. */
const LAUNCHERS: Readonly<Record<string, RegExp>> = {
  pnpm: /^(?:exec|dlx)$/,
  npm: /^(?:exec|x)$/,
  yarn: /^(?:exec|dlx)$/,
  bun: /^x$/,
  uv: /^run$/,
  poetry: /^run$/,
  pipenv: /^run$/,
  bundle: /^exec$/,
};
const BARE_LAUNCHERS = new Set(['npx', 'bunx', 'uvx', 'pnpx']);
/** What `pnpm` and `yarn` run by its bare name, with a script after it. */
const RUNS_SCRIPTS = /^(?:node|tsx|ts-node|vite-node)$/;

/** They run the command after them; these of their flags take a value of their own. */
const WRAPPERS: Readonly<Record<string, string>> = {
  env: '-u -C',
  time: '-o -f',
  nohup: '',
  exec: '-a',
  command: '',
  builtin: '',
  nice: '-n',
  sudo: '-u -g -h -p -C -r -t',
  doas: '-u -C',
  timeout: '-s -k',
  gtimeout: '-s -k',
  xargs: '-a -d -E -I -L -n -P -s -J -R -S',
  watch: '-n',
  caffeinate: '-t -w',
  sshpass: '-p -f -d -P',
  stdbuf: '-i -o -e',
  arch: '',
  setsid: '',
};
const KEYWORDS = new Set([
  ...['do', 'then', 'else', 'elif', 'if', 'while', 'until', '!', '{', ')', 'try', 'finally'],
]);
const ASSIGNMENT = /^[A-Za-z_]\w*\+?=/;
const DURATION = /^\d+(?:\.\d+)?[smhd]?$/;
/** They take a value of their own before the subcommand: `git -C folder status`. */
const WITH_VALUE = new Set([
  ...['-C', '-c', '-f', '-F', '-H', '-n', '-R', '--cwd', '--config', '--context', '--dir'],
  ...['--file', '--filter', '--git-dir', '--manifest-path', '--namespace', '--prefix', '--repo'],
  ...['--work-tree', '-p', '--project-name', '--profile', '--env-file', '--with', '--python'],
]);
/** The same for `ssh`, whose options may stand in one word, and for `docker exec`. */
const SSH_VALUES = /^-[46AaCfGgKkMNnqsTtVvXxYy]*[BbcDEeFIiJLlmOoPpQRSWw]$/;
const EXEC_VALUES = /^(?:-[dit]*[cenuw]|--(?:container|env|env-file|index|user|workdir))$/;
/** Commands that start commands, so many at most: what is further in counts as not read. */
const MAX_LEVELS = 12;
/** What could not be read: a command without a name, which nothing here tells anything of. */
const UNREAD: Simple = {
  program: '',
  id: '',
  words: [],
  launcher: '',
  writes: [],
  input: null,
  runs: [],
};
export const SHELLS = new Set(['sh', 'bash', 'zsh', 'dash', 'fish', 'pwsh', 'powershell', 'cmd']);

export const isFlag = (word: string) => word.startsWith('-');
/** What a program is told to do, as `build` or `db:migrate`: no path, no file, no option. */
export const isSaying = (word: string) => /^[a-z][a-z:_-]*$/i.test(word);
export const programOf = (word: string) => word.split(/[\\/]/).at(-1) || word;
/** `git` of `Git.exe`, `rimraf` of `rimraf@5`. */
const idOf = (program: string) =>
  program
    .toLowerCase()
    .replace(/(.)@[^@]*$/, '$1')
    .replace(/\.(?:exe|cmd)$/, '');

/** From the subcommand on; `cargo +nightly` names a toolchain before it. */
export function withoutOptions(words: readonly string[]): readonly string[] {
  let from = 0;
  while (/^[-+]/.test(words[from] ?? '')) from += WITH_VALUE.has(words[from] ?? '') ? 2 : 1;
  return from < words.length ? words.slice(from) : words;
}

/** Where the command a wrapper runs begins. */
function pastWrapper(words: readonly string[], from: number, id: string): number {
  const withValue = (WRAPPERS[id] ?? '').split(' ');
  let at = from + 1;
  for (;;) {
    const word = words[at] ?? '';
    if (isFlag(word)) at += withValue.includes(word) ? 2 : 1;
    else if (ASSIGNMENT.test(word)) at += 1;
    else break;
  }
  return /^g?timeout$/.test(id) && DURATION.test(words[at] ?? '') ? at + 1 : at;
}

/** Past what only leads to the program: `do`, `FOO=1`, `$out =`, `sudo -u me`. */
function start(words: readonly string[]): number {
  let at = 0;
  for (;;) {
    const word = words[at] ?? '';
    const id = idOf(programOf(word));
    // `command -v node` asks where it is, and runs nothing.
    const isAsking = id === 'command' && /^-[vV]$/.test(words[at + 1] ?? '');
    if (id in WRAPPERS && !isAsking) at = pastWrapper(words, at, id);
    else if (/^\$\w+$/.test(word) && words[at + 1] === '=') at += 2;
    else if (ASSIGNMENT.test(word) || KEYWORDS.has(word)) at += 1;
    else return at;
  }
}

/** The program a launcher starts, with the launcher's own words before it. */
function launched(program: string, words: readonly string[], level: number): Simple | null {
  const id = idOf(program);
  const [first = ''] = words;
  const isDirect = /^(?:pnpm|yarn)$/.test(id) && RUNS_SCRIPTS.test(first);
  if (!isDirect && !BARE_LAUNCHERS.has(id) && !LAUNCHERS[id]?.test(first)) return null;
  const from = isDirect || BARE_LAUNCHERS.has(id) ? 0 : 1;
  const rest = withoutOptions(words.slice(from));
  if (rest.length === 0 || isFlag(rest[0] ?? '')) return null;
  const inner = simpleOf({ words: [...rest], writes: [], input: null }, level + 1);
  const launcher = [program, ...words.slice(0, from), inner?.launcher ?? ''].join(' ').trim();
  return inner && { ...inner, launcher };
}

function simpleOf(piece: Piece, level: number): Simple | null {
  if (level > MAX_LEVELS) return UNREAD;
  const { writes, input } = piece;
  // `> a.log` alone is `: > a.log`.
  if (piece.words.length === 0) return { ...UNREAD, program: ':', id: ':', writes, input };
  const words = piece.words.slice(start(piece.words));
  if (words.length === 0) return null;
  const program = programOf(words[0] ?? '');
  const id = idOf(program);
  const given = words.slice(1);
  const own = WITH_SUBCOMMAND.has(id) ? withoutOptions(given) : given;
  const from = launched(program, own, level);
  if (from) return { ...from, writes, input };
  const runs = runsOf(id, own, level);
  return { program, id, words: own, launcher: '', writes, input, runs };
}

function pastOptions(words: readonly string[], from: number, withValue: RegExp): number {
  let at = from;
  while (isFlag(words[at] ?? '')) at += withValue.test(words[at] ?? '') ? 2 : 1;
  return at;
}

export interface Elsewhere {
  /** As the command says it: `me@example.com`, `compose exec web`. */
  place: string;
  /** What is run there. */
  given: readonly string[];
}

/** For a program that runs something on another computer or in a container. */
export function elsewhere(id: string, words: readonly string[]): Elsewhere | null {
  if (id === 'ssh') {
    const at = pastOptions(words, 0, SSH_VALUES);
    const place = words[at];
    // More options may stand behind the computer's name.
    return place ? { place, given: words.slice(pastOptions(words, at + 1, SSH_VALUES)) } : null;
  }
  if (!/^(?:docker|podman|kubectl)$/.test(id)) return null;
  const [first = ''] = words;
  const isGroup = /^(?:compose|container)$/.test(first);
  const own = isGroup ? withoutOptions(words.slice(1)) : words;
  const at = pastOptions(own, 1, EXEC_VALUES);
  const name = own[at];
  if (own[0] !== 'exec' || !name) return null;
  const divider = own.indexOf('--', at);
  return {
    place: isGroup ? `${first} exec ${name}` : `exec ${name}`,
    given: own.slice((divider < 0 ? at : divider) + 1),
  };
}

/** What `find` runs for each file: from an `-exec` to the `;` or the `{} +` that ends it. */
function forEachFile(words: readonly string[]): string[][] {
  const found: string[][] = [];
  let own: string[] | null = null;
  for (const word of words) {
    if (own === null) {
      if (!/^-(?:exec|ok)(?:dir)?$/.test(word)) continue;
      own = [];
      found.push(own);
    } else if (word === ';' || (word === '+' && own.at(-1) === '{}')) own = null;
    else own.push(word);
  }
  return found;
}

/** What a program starts for itself: on another computer, in a container, for each file. */
function runsOf(id: string, words: readonly string[], level: number): readonly Simple[] {
  const one = (found: readonly string[]) => {
    const inner = simpleOf({ words: [...found], writes: [], input: null }, level + 1);
    return inner ? expanded(inner, level + 1) : [];
  };
  if (id === 'find') return forEachFile(words).flatMap(one);
  const away = elsewhere(id, words);
  if (away && id === 'ssh') {
    const { simples, inner } = readShell(away.given.join(' '), level + 1);
    return [...simples, ...inner];
  }
  if (away) return one(away.given);
  if (/^(?:docker|podman)$/.test(id) && words.slice(0, 2).includes('run')) {
    // Which word of `docker run` names the image is not told; a shell's own name is.
    const shell = words.findIndex((word) => SHELLS.has(idOf(programOf(word))));
    return shell > 0 ? one(words.slice(shell)) : [];
  }
  return [];
}

/** A shell with a script in hand is the script; any other command stays itself. */
function expanded(simple: Simple, level: number): readonly Simple[] {
  if (!SHELLS.has(simple.id)) return [simple];
  const { words } = simple;
  const flag = words.findIndex((word) => /^-[a-z]*c$|^-Command$|^\/c$/i.test(word));
  const isNamed = words.some((word) => !isFlag(word));
  const script = flag >= 0 ? words[flag + 1] : isNamed ? undefined : (simple.input ?? undefined);
  if (script === undefined) return [simple];
  const { simples, inner } = readShell(script, level + 1);
  const writes = simple.writes;
  // What the script says goes where the shell's own output goes.
  const last = simples.at(-1);
  const all = last && writes.length > 0 ? [...simples.slice(0, -1), { ...last, writes }] : simples;
  return [...all, ...inner];
}

export function readShell(command: string, level = 0): ShellLine {
  const { pieces, inner, isWhole } = takeApart(command);
  const readAll = (found: readonly Piece[]) =>
    found.flatMap((piece) => {
      const simple = simpleOf(piece, level);
      return simple ? expanded(simple, level) : [];
    });
  return { simples: readAll(pieces), inner: [...readAll(inner), ...(isWhole ? [] : [UNREAD])] };
}
