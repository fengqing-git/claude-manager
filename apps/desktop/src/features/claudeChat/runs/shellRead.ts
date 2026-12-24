// What a shell command does, read from its words alone: whether it only looks, which files it
// changes, what it runs, and whether it must keep a line of its own (`shellRisk.ts`).
import { baseName } from '@/lib/paths';
import { aboutOf } from './scriptWords';
import { editsOf, isEmptying, isSetup, lookOf, pastScript, riskOf, worst } from './shellRisk';
import { deletingStatements, isNamed, mayChange, scriptOf } from './shellScript';
import {
  elsewhere,
  isFlag,
  isSaying,
  programOf,
  readShell,
  SHELLS,
  type ShellLine,
  type Simple,
  scriptFor,
  WITH_SUBCOMMAND,
  withoutOptions,
} from './shellSimples';
import {
  CHECKS,
  FETCHERS,
  FIXES,
  INTERPRETERS,
  READERS,
  type ShellLook,
  type ShellRisk,
  SOURCING,
  SUBCOMMANDS,
} from './shellTables';
import { unique } from './unique';

export interface About {
  /** The first sentence of the script a line hands over. */
  words: string;
  /** The rest of that line. */
  by: string;
}

export interface ShellRead {
  /** Its first line, past the folder it goes to first. */
  line: string;
  /** For a line that hands a script over: what the script says it is for. */
  about: About | null;
  /** What it looks at, when it only looks; null when it may change something. */
  look: ShellLook | null;
  /** The files a reading command names; a `*` in one stands for what the line does not tell. */
  files: readonly string[];
  /** The files it changes, when that is all it does. */
  edits: readonly string[];
  /** What it runs: `pnpm vitest`, `cargo test`; of several, joined by `&&`. */
  name: string;
  /** What its first command was given beyond its name: what differs from one call to the next. */
  rest: string;
  risk: ShellRisk | null;
  /** The part of it the risk is in, without what stands around it. */
  risky: string;
}

const MAX_RISKY_CHARS = 200;
/** The sign of a heredoc, with the `-` before it that only says where the script comes from. */
const HEREDOC = /(?:\s+-)?\s*(?<!<)<<-?(?!<)\s*(?:'[^'\n]*'|"[^"\n]*"|\\?[\w.-]+)/;
/** The site in an address, without who signs in there. */
const SITE = /^(?:https?:\/\/(?:[^/@]*@)?|(?=localhost\b|127\.))([^/?#]+)/i;
/** Words that only lead to the one that says it: `npm run build`. */
const PASSING_ON = new Set(['run', 'exec', 'dlx', 'x', 'tool']);

/** They put a word of their own into a file: `echo "exit $?" >> a.log`. */
const NOTES = /^(?:echo|printf|date)$/;
const KEPT = /^(?:\/private)?(?:\/var)?\/tmp\/|\.(?:log|out)$/;

/** The files that get more than notes. */
const writtenBy = (simples: readonly Simple[]) =>
  new Set(
    simples.flatMap((each) => (NOTES.test(each.id) ? [] : [...each.writes, ...editsOf(each)])),
  );

/**
 * `| tee /tmp/a.log` only keeps what the command before it says, and a note goes where another
 * command of the same line writes, or into such a log.
 */
function isKeeping(simple: Simple, written: ReadonlySet<string>): boolean {
  const isNote = NOTES.test(simple.id);
  if (!isNote && simple.id !== 'tee') return false;
  const files = editsOf(simple);
  return (
    (isNote && files.every((file) => written.has(file))) ||
    files.flatMap(simple.spelled).every((file) => KEPT.test(file))
  );
}

/** A program and what it was given: `pnpm vitest` and `a.test.ts` of `pnpm vitest run a.test.ts`. */
function ownNameOf(simple: Simple): { name: string; rest: string } {
  const { program, id, words } = simple;
  if (INTERPRETERS.test(id) || SHELLS.has(id)) {
    const { module, file, rest } = scriptOf(simple);
    if (module !== null) return { name: `${program} -m ${module}`, rest: rest.join(' ') };
    if (file !== null && isNamed(file)) {
      return { name: `${program} ${baseName(file)}`, rest: rest.join(' ') };
    }
    return { name: program, rest: words.filter((word) => word !== '-').join(' ') };
  }
  if (SOURCING.test(id)) {
    return { name: `source ${programOf(words[0] ?? '')}`, rest: words.slice(1).join(' ') };
  }
  // What was done or asked elsewhere says where: `ssh example.com`, `curl example.com`.
  const away = elsewhere(id, words);
  if (away) return { name: `${program} ${away.place}`, rest: away.given.join(' ') };
  if (FETCHERS.has(id)) {
    const [site] = words.flatMap((word) => SITE.exec(word)?.[1] ?? []);
    return { name: site ? `${program} ${site}` : program, rest: words.join(' ') };
  }
  const [sub = '', next = ''] = words;
  // `vite build` and `vite dev` are not the same thing; `eslint src` and `eslint test` are, and
  // so is one script with whatever it is given.
  const isTold =
    WITH_SUBCOMMAND.has(id) || (isSaying(sub) && !CHECKS.test(id) && !id.includes('.'));
  if (!isTold || sub === '' || isFlag(sub)) return { name: program, rest: words.join(' ') };
  if (SUBCOMMANDS[id]?.groups?.test(sub)) {
    const [own = '', ...rest] = withoutOptions(words.slice(1));
    return { name: `${program} ${sub} ${own}`.trim(), rest: rest.join(' ') };
  }
  const until = PASSING_ON.has(sub) && next !== '' && !isFlag(next) ? 2 : 1;
  // `vitest run a.test.ts` differs from the next by the file, not by its `run`.
  const from = PASSING_ON.has(words[until] ?? '') ? until + 1 : until;
  return {
    name: [program, ...words.slice(0, until).map(baseName)].join(' '),
    rest: words.slice(from).join(' '),
  };
}

/** A check that also changes what it checks says so in its name: `pnpm biome --write`. */
function nameOf(simple: Simple): { name: string; rest: string } {
  const files = editsOf(simple);
  if (files.length > 0) {
    return { name: [simple.program, ...files.map(baseName)].join(' '), rest: '' };
  }
  const { name, rest } = ownNameOf(simple);
  const fixes = simple.words.filter((word) => FIXES.test(word) && !name.includes(word));
  return { name: [simple.launcher, name, ...fixes].filter(Boolean).join(' '), rest };
}

/** The files a reading command names, not its script or a number of lines. */
function filesRead(simple: Simple): readonly string[] {
  const { id, words } = simple;
  if (!READERS.has(id)) return [];
  const given = /^g?(?:sed|awk)$/.test(id)
    ? pastScript(simple)
    : words.filter((word) => !isFlag(word));
  return given.filter((word) => !/^\+?\d+$/.test(word)).flatMap((word) => simple.spelled(word));
}

/** `*.ts`, `{a,b}.ts`: which files these are, and how many, is not told. */
const isOpen = (file: string) => /[*?]|(?<!\$)\{/.test(file);

/** But for a `chmod` of a file it has just written, which is part of writing it. */
function withoutChmod(simples: readonly Simple[]): readonly Simple[] {
  const written = new Set<string>();
  const known = (file: string) => file.replace(/^\.\//, '');
  return simples.filter((simple) => {
    const [mode = '', ...files] = simple.words;
    const isIts = files.length > 0 && files.every((file) => written.has(known(file)));
    if (simple.id === 'chmod' && !isFlag(mode) && isIts) return false;
    for (const file of editsOf(simple)) written.add(known(file));
    return true;
  });
}

/** As it was given, but for what a line has no room for: `git commit -m …`. */
const inShort = (simple: Simple) =>
  [
    simple.launcher,
    simple.program,
    ...simple.words.map((word) => word.split('\n')[0]?.replaceAll('$(…)', '…')),
    ...(isEmptying(simple) ? ['>', ...simple.writes] : []),
  ]
    .filter(Boolean)
    .join(' ');

/** The files each part of a command names, as running one does. */
const named = ({ program, words }: Simple) => [program, ...words].map(baseName);

/** Whether a later part of the same command names a file this one wrote. */
function usedLater(simples: readonly Simple[]): (file: string, at: number) => boolean {
  const last = new Map(simples.flatMap((simple, at) => named(simple).map((name) => [name, at])));
  return (file, at) => (last.get(baseName(file)) ?? -1) > at;
}

/** A part of a command that keeps it on a line of its own, and why. */
interface Risky {
  risk: ShellRisk;
  words: string;
}

const scriptRisks = ({ simples, inner }: ShellLine) => [...simples, ...inner].flatMap(ownRisk);

/** Of a script on the line, the statements that delete: `python3 -` tells nothing. */
function ownRisk(simple: Simple): Risky[] {
  const risk = riskOf(simple);
  if (risk === null) return [];
  const code = INTERPRETERS.test(simple.id) ? scriptOf(simple).text : null;
  const told = deletingStatements(code ?? '');
  return (told.length > 0 ? told : [inShort(simple)]).map((words) => ({ risk, words }));
}

const sameFile = (one: string, other: string) =>
  one.replace(/^(?:\.\/)+/, '') === other.replace(/^(?:\.\/)+/, '');

/** Whether a command runs this very file: `./a.sh`, `bash -x a.sh`; `bash -n a.sh` only reads it. */
function runsFile(simple: Simple, file: string): boolean {
  const { id, path, words } = simple;
  if (/[\\/]/.test(path) && sameFile(path, file)) return true;
  if (SOURCING.test(id)) return sameFile(words[0] ?? '', file);
  if (!SHELLS.has(id) && !INTERPRETERS.test(id)) return false;
  const script = scriptOf(simple).file;
  const before = script === null ? [] : words.slice(0, words.indexOf(script));
  return (
    script !== null && sameFile(script, file) && before.every((word) => /^-[BIeux]+$/.test(word))
  );
}

/** What a script does that is written and run in one go. */
function savedRisk(simple: Simple, at: number, simples: readonly Simple[]): Risky[] {
  const { input } = simple;
  if (input === null) return [];
  const files = editsOf(simple);
  const later = simples.slice(at + 1);
  const whole = (risk: ShellRisk | null) => (risk ? [{ risk, words: inShort(simple) }] : []);
  const runner = later.find((each) => files.some((file) => runsFile(each, file)));
  if (runner) {
    const isCode = INTERPRETERS.test(runner.id) || /^#!(?!.*\b(?:ba|z|da|k)?sh\b)/.test(input);
    if (!isCode) return scriptRisks(readShell(input));
    if (!mayChange(input)) return [];
    const told = deletingStatements(input);
    return told.length > 0 ? told.map((words) => ({ risk: 'unsure', words })) : whole('unsure');
  }
  // Named again, it may be run or not: only that it may is told.
  const names = files.map(baseName);
  const users = later.filter((each) => named(each).some((name) => names.includes(name)));
  if (users.length === 0) return [];
  const isShell = users.some(
    ({ id }) => SHELLS.has(id) || SOURCING.test(id) || /\.(?:sh|bash|zsh|command)$/.test(id),
  );
  if (!isShell) return whole(mayChange(input) ? 'unsure' : null);
  return whole(worst(scriptRisks(readShell(input)).map(({ risk }) => risk)));
}

/** `python3 - <<'E'` tells nothing of itself: what its script says first does. */
function aboutIt(line: string, first: Simple | null): About | null {
  // With a second one on the line, which of them is whose is not looked into.
  if (!first || first.input === null || line.split('<<').length !== 2) return null;
  if (!HEREDOC.test(line)) return null;
  const isRun = INTERPRETERS.test(first.id) && scriptOf(first).text === first.input;
  const words = isRun || scriptFor(first) === first.input ? aboutOf(first.input) : '';
  return words ? { words, by: line.replace(HEREDOC, '') } : null;
}

export function shellRead(command: string): ShellRead {
  const { simples: whole, inner, from, first } = readShell(command);
  const simples = withoutChmod(whole);
  const all = [...simples, ...inner];
  const risky = all.flatMap((simple, at) => [
    ...ownRisk(simple),
    ...savedRisk(simple, at, simples),
  ]);
  const doing = simples.filter((simple) => !isSetup(simple));
  const isLook = (simple: Simple) => lookOf(simple) !== null;
  const acting = doing.filter((simple) => !isLook(simple));
  const isHarmless = inner.every((simple) => isSetup(simple) || isLook(simple));
  const look = doing[0] && acting.length === 0 && isHarmless ? lookOf(doing[0]) : null;
  const files = doing.flatMap(filesRead);
  const isTold = files.length > 0 && !files.some(isOpen);
  const edits = unique(acting.flatMap(editsOf));
  const onlyEdits = isHarmless && acting.every((simple) => editsOf(simple).length > 0);
  const written = writtenBy(acting);
  const said = acting.filter((simple) => !isKeeping(simple, written));
  const doers = said.length > 0 ? said : acting.length > 0 ? acting : doing.slice(0, 1);
  const isUsedLater = usedLater(doers);
  // A script it writes only to run it is told by the run.
  const shown = doers.filter((simple, at) => {
    const files = editsOf(simple);
    return files.length === 0 || !files.every((file) => isUsedLater(file, at));
  });
  const told = shown.map(nameOf);
  const names = unique(told.map(({ name }) => name));
  const line = command.slice(from).trim().split('\n', 1)[0] ?? '';
  return {
    line,
    about: aboutIt(line, first),
    // What it read cannot be counted: only that it looked is told.
    look: look === 'read' && !isTold ? 'other' : look,
    files: files.filter((file) => /[^*?{}]/.test(baseName(file))),
    edits: acting.length > 0 && onlyEdits ? edits : [],
    name: names.join(' && ') || line,
    rest: told[0]?.rest ?? '',
    // Nothing that reads as a command, or one cut for its length: what it did is not known.
    risk: command.trim() === '' ? 'unsure' : worst(risky.map(({ risk }) => risk)),
    risky: unique(risky.map(({ words }) => words.slice(0, MAX_RISKY_CHARS)))
      .filter(Boolean)
      .join(' · '),
  };
}
