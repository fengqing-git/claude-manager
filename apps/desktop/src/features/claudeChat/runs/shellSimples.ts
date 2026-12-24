// The programs a shell line runs, one after another, as far as its words alone tell: what only
// leads to a command (`FOO=1`, `do`, `timeout 30`, `npx`) is taken off it, and a script handed to a
// shell is read as part of the line.
import { namesOf, spelled } from './shellLoops';
import { type Given, type Piece, SUBSTITUTED, takeApart } from './shellWords';

export interface Simple {
  /** As the line gives it, with the folder it is in. */
  path: string;
  /** Its name without that folder. */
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
  /** One of its words, once for each file a loop puts there; a `*` is what the line leaves open. */
  spelled(word: string): readonly string[];
}

export interface ShellLine {
  simples: readonly Simple[];
  /** The commands inside its words, which run first. */
  inner: readonly Simple[];
  /** Where its work begins, past the folder it goes to first; 0 for the whole of it. */
  from: number;
  /** The command that stands there. */
  first: Simple | null;
}

/** Programs whose next word says what they do. */
export const WITH_SUBCOMMAND = new Set([
  ...['git', 'gh', 'glab', 'cargo', 'pnpm', 'npm', 'yarn', 'bun', 'docker', 'podman', 'kubectl'],
  ...['go', 'just', 'make', 'gmake', 'brew', 'uv', 'pip', 'pip3', 'poetry', 'dotnet', 'swift'],
  ...['terraform', 'tofu', 'helm', 'gem', 'bundle', 'rake', 'composer', 'mvn', 'gradle', 'gradlew'],
  ...['conda', 'apt', 'apt-get', 'dnf', 'yum', 'snap', 'port', 'winget', 'choco', 'scoop'],
  ...['deno', 'rustup', 'flutter', 'dart', 'xcrun', 'adb', 'tmux', 'task', 'mage', 'turbo', 'nx'],
  ...['playwright', 'cypress', 'ruff', 'biome', 'docker-compose', 'podman-compose'],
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
/** `A=1`, and `$env:A="1"` in PowerShell. */
const ASSIGNMENT = /^(?:\$env:)?[a-z_]\w*\+?=/i;
/** PowerShell's `$env:PATH = "…"`, whose parts stand apart. */
const SETS_VALUE = /^\$(?:env:\w+|ErrorActionPreference)$/i;
const GOES_TO = /^(?:cd|chdir|pushd|sl|set-location)$/;
const DURATION = /^\d+(?:\.\d+)?[smhd]?$/;
/** They take a value of their own before the subcommand: `git -C folder status`. */
const WITH_VALUE = new Set([
  ...['-C', '-c', '-f', '-F', '-H', '-n', '-R', '--cwd', '--config', '--context', '--dir'],
  ...['--file', '--filter', '--git-dir', '--manifest-path', '--namespace', '--prefix', '--repo'],
  ...['--work-tree', '-p', '--project-name', '--profile', '--env-file', '--with', '--python'],
]);
/** The same for `adb`, which names the device first, and for a shell: `bash -o pipefail`. */
const ADB_VALUES = /^-[HLPst]$/;
const SHELL_VALUES = /^(?:-[a-zA-Z]*[oO]|--(?:rcfile|init-file))$/;
/** The same for `ssh`, whose options may stand in one word, and for `docker exec`. */
const SSH_VALUES = /^-[46AaCfGgKkMNnqsTtVvXxYy]*[BbcDEeFIiJLlmOoPpQRSWw]$/;
const EXEC_VALUES = /^(?:-[dit]*[cenuw]|--(?:container|env|env-file|index|user|workdir))$/;
/** Commands that start commands, so many at most: what is further in counts as not read. */
const MAX_LEVELS = 12;
/** What could not be read: a command without a name, which nothing here tells anything of. */
const UNREAD: Simple = {
  path: '',
  program: '',
  id: '',
  words: [],
  launcher: '',
  writes: [],
  input: null,
  runs: [],
  spelled: (word) => [word],
};
export const SHELLS = new Set(['sh', 'bash', 'zsh', 'dash', 'fish', 'pwsh', 'powershell', 'cmd']);
/** Behind their flag for it, all there is on the line is the script. */
const WINDOWS_SHELL = /^(?:pwsh|powershell|cmd)$/;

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

/** `$env:A = "1"`. */
const isApart = (words: readonly string[]) =>
  words.length === 3 && /^\+?=$/.test(words[1] ?? '') && SETS_VALUE.test(words[0] ?? '');
/** `A=1 B=2`: it gives names their values and runs nothing. */
const isAssignment = (words: readonly string[]) =>
  isApart(words) || (words.length > 0 && words.every((word) => ASSIGNMENT.test(word)));

/** `export PATH=/opt/bin:$PATH`, `$env:PATH = "…"`, and no other name with it. */
function setsPath(words: readonly string[]): boolean {
  const given = words[0] === 'export' ? words.slice(1) : words;
  const [first = ''] = given;
  if (isApart(given)) return /^\$env:path$/i.test(first);
  return given.length === 1 && /^(?:PATH|\$env:(?:PATH|Path|path))\+?=/.test(first);
}

/** `cd app`, `export PATH=…`: it only says where the commands behind it run. */
function isPlace({ words, writes, input }: Piece): boolean {
  if (writes.length > 0 || input !== null) return false;
  if (words.some((word) => word.includes(SUBSTITUTED))) return false;
  return GOES_TO.test(idOf(words[0] ?? '')) || setsPath(words);
}

/** Of the pieces of a command, the one its work begins with; 0 where nothing leads to it. */
function workOf(command: string, pieces: readonly Piece[]): number {
  if (command.slice(0, pieces[0]?.from).trim() !== '') return 0;
  const at = pieces.findIndex((piece) => !isPlace(piece) || !/^(?:&&|;|\n)$/.test(piece.end));
  const work = pieces[at];
  return work && !isPlace(work) ? at : 0;
}

/** From the subcommand on; `cargo +nightly` names a toolchain before it. */
export function withoutOptions(words: readonly string[], id = ''): readonly string[] {
  const hasValue = (word: string) => (id === 'adb' ? ADB_VALUES.test(word) : WITH_VALUE.has(word));
  let from = 0;
  while (/^[-+]/.test(words[from] ?? '')) from += hasValue(words[from] ?? '') ? 2 : 1;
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
  const inner = simpleOf(bare(rest), level + 1);
  const launcher = [program, ...words.slice(0, from), inner?.launcher ?? ''].join(' ').trim();
  return inner && { ...inner, launcher };
}

/** A command that another one starts. */
const bare = (words: readonly string[]): Given => ({ words: [...words], writes: [], input: null });

function simpleOf({ words: all, writes, input }: Given, level: number): Simple | null {
  if (level > MAX_LEVELS) return UNREAD;
  // `> a.log` alone is `: > a.log`.
  if (all.length === 0) return { ...UNREAD, program: ':', id: ':', writes, input };
  if (isAssignment(all)) return null;
  const words = all.slice(start(all));
  const [path] = words;
  if (path === undefined) return null;
  const program = programOf(path);
  const id = idOf(program);
  const given = words.slice(1);
  const own = WITH_SUBCOMMAND.has(id) ? withoutOptions(given, id) : given;
  const from = launched(program, own, level);
  if (from) return { ...from, writes, input };
  const runs = runsOf(id, own, level);
  return { ...UNREAD, path, program, id, words: own, writes, input, runs };
}

function pastOptions(words: readonly string[], from: number, withValue: RegExp): number {
  let at = from;
  while (isFlag(words[at] ?? '')) at += withValue.test(words[at] ?? '') ? 2 : 1;
  return at;
}

const CONTAINER = /^(?:docker|podman)(?:-compose)?$/;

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
  if (!CONTAINER.test(id) && id !== 'kubectl') return null;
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
    const inner = simpleOf(bare(found), level + 1);
    return inner ? expanded(inner, level + 1) : [];
  };
  if (id === 'find') return forEachFile(words).flatMap(one);
  const away = elsewhere(id, words);
  if (away && id === 'ssh') {
    const { simples, inner } = readShell(away.given.join(' '), level + 1);
    return [...simples, ...inner];
  }
  if (away) return one(away.given);
  if (CONTAINER.test(id) && words.slice(0, 2).includes('run')) {
    // Which word of `docker run` names the image is not told; a shell's own name is.
    const shell = words.findIndex((word) => SHELLS.has(idOf(programOf(word))));
    return shell > 0 ? one(words.slice(shell)) : [];
  }
  return [];
}

/** The script a shell is given on the line: behind `-c`, or by a heredoc. */
export function scriptFor({ id, words, input }: Simple): string | null {
  if (!SHELLS.has(id)) return null;
  if (WINDOWS_SHELL.test(id)) {
    const flag = words.findIndex((word) => /^(?:[-/]c(?:om\w*)?|\/k)$/i.test(word));
    const given = words.slice(flag + 1).join(' ');
    if (flag >= 0 && given !== '-') return given;
    return words.every(isFlag) ? input : null;
  }
  // `bash -o pipefail -c -- 'rm x'`: its options stand on both sides of the flag.
  const at = pastOptions(words, 0, SHELL_VALUES);
  const has = (flag: RegExp) => words.slice(0, at).some((word) => flag.test(word));
  if (has(/^-[a-zA-Z]*c[a-zA-Z]*$/)) return words[at] ?? null;
  return at >= words.length || has(/^-[a-zA-Z]*s[a-zA-Z]*$/) ? input : null;
}

/** A shell with a script in hand is the script; any other command stays itself. */
function expanded(simple: Simple, level: number): readonly Simple[] {
  const script = scriptFor(simple);
  if (script === null) return [simple];
  const { simples, inner } = readShell(script, level + 1);
  const { writes } = simple;
  // What the script says goes where the shell's own output goes.
  const last = simples.at(-1);
  const all = last && writes.length > 0 ? [...simples.slice(0, -1), { ...last, writes }] : simples;
  return [...all, ...inner];
}

export function readShell(command: string, level = 0): ShellLine {
  const { pieces, inner, isWhole } = takeApart(command);
  // Each is read once: a command behind a command behind a command is read again with every one.
  const readAll = (found: readonly Piece[]) =>
    found.map((piece) => ({ piece, simple: simpleOf(piece, level) }));
  const whole = (found: ReturnType<typeof readAll>) =>
    found.flatMap(({ simple }) => (simple ? expanded(simple, level) : []));
  const names = namesOf(command, pieces);
  const own = readAll(pieces).map(({ piece, simple }, at) => ({
    piece,
    simple: simple && { ...simple, spelled: (word: string) => spelled(word, at, names) },
  }));
  const work = workOf(command, pieces);
  return {
    simples: whole(own),
    inner: [...whole(readAll(inner)), ...(isWhole ? [] : [UNREAD])],
    from: work > 0 ? (pieces[work]?.from ?? 0) : 0,
    first: own[work]?.simple ?? null,
  };
}
