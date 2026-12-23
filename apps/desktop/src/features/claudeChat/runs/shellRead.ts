// What a shell command does, read from its words alone: whether it only looks, which files it
// changes, what it runs, and whether it must keep a line of its own (`shellRisk.ts`).
import { baseName } from '@/lib/paths';
import { editsOf, isEmptying, isSetup, lookOf, riskOf, savedScriptRisk, worst } from './shellRisk';
import { isNamed, scriptOf } from './shellScript';
import {
  elsewhere,
  isFlag,
  isSaying,
  programOf,
  readShell,
  SHELLS,
  type Simple,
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

export interface ShellRead {
  /** What it looks at, when it only looks; null when it may change something. */
  look: ShellLook | null;
  /** The files a reading command names. */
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
/** The site in an address, without who signs in there. */
const SITE = /^(?:https?:\/\/(?:[^/@]*@)?|(?=localhost\b|127\.))([^/?#]+)/i;
/** Words that only lead to the one that says it: `npm run build`. */
const PASSING_ON = new Set(['run', 'exec', 'dlx', 'x', 'tool']);

/** `| tee /tmp/a.log` only keeps what the command before it says. */
const isKeeping = (simple: Simple) =>
  simple.id === 'tee' &&
  editsOf(simple).every((file) => /^(?:\/private)?(?:\/var)?\/tmp\/|\.(?:log|out)$/.test(file));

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

/** A file a reading command names, not its script or a range of lines. */
function filesRead({ id, words }: Simple): string[] {
  if (!READERS.has(id)) return [];
  const given = words.filter((word) => !isFlag(word) && !/^\d+$/.test(word));
  return /^(?:g?sed|g?awk)$/.test(id) ? given.slice(1) : given;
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
    .join(' ')
    .slice(0, MAX_RISKY_CHARS);

/** The files each part of a command names, as running one does. */
const named = ({ program, words }: Simple) => [program, ...words].map(baseName);

/** Whether a later part of the same command names a file this one wrote. */
function usedLater(simples: readonly Simple[]): (file: string, at: number) => boolean {
  const last = new Map(simples.flatMap((simple, at) => named(simple).map((name) => [name, at])));
  return (file, at) => (last.get(baseName(file)) ?? -1) > at;
}

/** A script written and run in one go does what its text says. */
function savedRisk(simple: Simple, at: number, simples: readonly Simple[]): ShellRisk | null {
  const { input } = simple;
  if (input === null) return null;
  const files = editsOf(simple).map(baseName);
  const runners = simples
    .slice(at + 1)
    .filter((each) => named(each).some((name) => files.includes(name)));
  if (runners.length === 0) return null;
  const isShell = runners.some(
    ({ id }) => SHELLS.has(id) || SOURCING.test(id) || /\.(?:sh|bash|zsh|command)$/.test(id),
  );
  return savedScriptRisk(input, isShell);
}

export function shellRead(command: string): ShellRead {
  const { simples, inner } = readShell(command);
  const all = [...simples, ...inner];
  const risks = all.map((simple, at) => worst([riskOf(simple), savedRisk(simple, at, simples)]));
  const doing = simples.filter((simple) => !isSetup(simple));
  const isLook = (simple: Simple) => lookOf(simple) !== null;
  const acting = doing.filter((simple) => !isLook(simple));
  const isHarmless = inner.every((simple) => isSetup(simple) || isLook(simple));
  const edits = unique(acting.flatMap(editsOf));
  const onlyEdits = isHarmless && acting.every((simple) => editsOf(simple).length > 0);
  const said = acting.filter((simple) => !isKeeping(simple));
  const doers = said.length > 0 ? said : acting.length > 0 ? acting : doing.slice(0, 1);
  const isUsedLater = usedLater(doers);
  const told = doers
    // A script it writes only to run it is told by the run.
    .filter((simple, at) => {
      const files = editsOf(simple);
      return files.length === 0 || !files.every((file) => isUsedLater(file, at));
    })
    .map(nameOf);
  const [firstLine = ''] = command.trim().split('\n');
  return {
    look:
      doing.length > 0 && acting.length === 0 && isHarmless && doing[0] ? lookOf(doing[0]) : null,
    files: doing.flatMap(filesRead),
    edits: acting.length > 0 && onlyEdits ? edits : [],
    name: unique(told.map(({ name }) => name)).join(' && ') || firstLine,
    rest: told[0]?.rest ?? '',
    // Nothing that reads as a command, or one cut for its length: what it did is not known.
    risk: command.trim() === '' ? 'unsure' : worst(risks),
    risky: all
      .filter((_, at) => risks[at] !== null)
      .map(inShort)
      .filter(Boolean)
      .join(' · '),
  };
}
