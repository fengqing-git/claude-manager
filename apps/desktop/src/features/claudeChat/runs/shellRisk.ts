// Whether one command only looks, and whether it deletes, publishes, stops something or may do any
// of that. Read from its words alone, so what is not known to be harmless never counts as a look,
// and what its words leave open is `unsure`: such a command keeps a line of its own.
import { isNamed, mayChange, scriptOf } from './shellScript';
import {
  isFlag,
  isSaying,
  programOf,
  SHELLS,
  type Simple,
  WITH_SUBCOMMAND,
  withoutOptions,
} from './shellSimples';
import {
  CHANGERS,
  CHECKS,
  DATABASES,
  DELETERS,
  DESTROYS,
  FETCHERS,
  INTERPRETERS,
  LOOKERS,
  READERS,
  SEARCHERS,
  SENDING,
  SENDS,
  SETTINGS,
  SETUP,
  type ShellLook,
  type ShellRisk,
  SOURCING,
  STOPPERS,
  SUBCOMMANDS,
  TARGETS,
} from './shellTables';

const RANKS: readonly ShellRisk[] = ['delete', 'publish', 'decides', 'unsure'];

/** What weighs most among the parts of a command. */
export function worst(risks: readonly (ShellRisk | null)[]): ShellRisk | null {
  return RANKS.find((risk) => risks.includes(risk)) ?? null;
}

/** `cleanUp-cache.sh` as its words: clean, up, cache, sh. */
const lettersOf = (word: string) =>
  word
    .replace(/([a-z])([A-Z])/g, '$1 $2')
    .toLowerCase()
    .split(/[^a-z]+/);

/** `--no-clean` says it does not, and `--rm` only takes away a container's own leavings. */
const NEGATED = /^--(?:no-.*|rm)$/;

const hasWord = (words: readonly string[], known: ReadonlySet<string>) =>
  words.some((word) => !NEGATED.test(word) && lettersOf(word).some((part) => known.has(part)));

const GIT_LOOKS = new Set([
  ...['log', 'status', 'show', 'diff', 'blame', 'annotate', 'ls-files', 'ls-tree', 'ls-remote'],
  ...['rev-parse', 'rev-list', 'describe', 'shortlog', 'cat-file', 'merge-base', 'cherry'],
  ...['for-each-ref', 'show-ref', 'name-rev', 'diff-tree', 'diff-index', 'diff-files', 'version'],
  ...['whatchanged', 'count-objects', 'check-ignore', 'check-attr', 'range-diff', 'var', 'help'],
  'merge-tree',
]);
const GIT_PUBLISHES = new Set([
  ...['commit', 'push', 'merge', 'rebase', 'tag', 'cherry-pick', 'revert', 'am', 'pull'],
]);
const GIT_HARMLESS = new Set(['add', 'fetch', 'init', 'clone', 'maintenance']);

const deletes = (words: readonly string[]) =>
  words.some((word) => /^(?:-[a-zA-Z]*[dD]|--delete|--force-delete)$/.test(word));

/** Given any of these, `git branch` and `git tag` list what there is and make nothing. */
const LISTS =
  /^(?:-l|--(?:list|show-current|(?:no-)?contains|(?:no-)?merged|points-at)(?:=.*)?|-n\d*)$/;
/** These only say how, and alone they list too; with a name behind them it is made. */
const LISTS_ALONE = {
  branch: /^(?:-[avr]+|--(?:all|remotes|(?:sort|format)=.*))$/,
  tag: /^--(?:sort|format)=/,
};
const MAKES =
  /^(?:-[a-zA-Z]*[cCdDfFmMstu][a-zA-Z]*|--(?:annotate|copy|delete|edit.*|file.*|force|message.*|move|(?:un)?set-upstream.*|sign|track.*))$/;

function gitLooks(words: readonly string[]): boolean {
  const [sub = '', ...given] = words;
  const [first = ''] = given;
  if (given.some((word) => word.startsWith('--output'))) return false;
  // It hands what it finds to a program of the reader's own.
  if (sub === 'grep') return !given.some((word) => /^(?:-[a-zA-Z]*O|--open-files)/.test(word));
  if (GIT_LOOKS.has(sub)) return true;
  switch (sub) {
    case 'reflog':
      return !/^(?:expire|delete)$/.test(first);
    case 'stash':
    case 'worktree':
    case 'submodule':
    case 'notes':
      return /^(?:list|show|status|summary)$/.test(first);
    case 'config':
      return given.some((word) => /^(?:-l|--list|--get.*|get|list)$/.test(word));
    case 'tag':
    case 'branch':
      return (
        !given.some((word) => MAKES.test(word)) &&
        (given.some((word) => LISTS.test(word)) ||
          given.every((word) => LISTS_ALONE[sub].test(word)))
      );
    case 'remote':
      return given.every(isFlag) || /^(?:show|get-url)$/.test(first);
    default:
      return false;
  }
}

const prunes = (words: readonly string[]) =>
  words.some((word) => /^(?:-[a-zA-Z]*[pP][a-zA-Z]*|--prune.*)$/.test(word));

/** What was changed and not committed, or a name others hold on to, is gone after these. */
function gitLoses(words: readonly string[]): boolean {
  const [sub = '', ...given] = words;
  const [first = ''] = given;
  switch (sub) {
    case 'clean':
    case 'rm':
    case 'filter-branch':
    case 'filter-repo':
      return true;
    case 'reset':
      return given.some((word) => /^--(?:hard|merge|keep)$/.test(word));
    case 'restore':
      return !given.includes('--staged') || given.includes('--worktree');
    case 'checkout':
    case 'switch':
      return given.some((word) => /^(?:--|\.|-f|--force|--discard-changes)$/.test(word));
    case 'branch':
    case 'tag':
    case 'update-ref':
      return deletes(given);
    case 'push':
      return (
        deletes(given) ||
        given.some((word) => /^(?:--mirror|--prune)$/.test(word) || /^:./.test(word))
      );
    case 'stash':
    case 'worktree':
    case 'remote':
    case 'notes':
    case 'reflog':
      return /^(?:remove|rm|drop|clear|prune|delete|expire)$/.test(first);
    case 'fetch':
    case 'gc':
      return prunes(given);
    default:
      return false;
  }
}

function gitRisk(words: readonly string[]): ShellRisk | null {
  const [sub = ''] = words;
  if (gitLoses(words)) return 'delete';
  if (GIT_PUBLISHES.has(sub)) return 'publish';
  return GIT_HARMLESS.has(sub) || sub === 'gc' || isFlag(sub) ? null : 'unsure';
}

/** The word that says what the program does: `ps` of `docker compose -f a.yml ps`. */
function subcommandOf({ id, words }: Simple): string {
  const [first = '', ...rest] = withoutOptions(words);
  return SUBCOMMANDS[id]?.groups?.test(first) ? (withoutOptions(rest)[0] ?? first) : first;
}

function subcommandRisk(simple: Simple): ShellRisk | null | undefined {
  const known = SUBCOMMANDS[simple.id];
  if (!known) return undefined;
  const sub = subcommandOf(simple);
  const said = known.isAnywhere ? simple.words : [sub, simple.words.join(' ')];
  const says = (does?: RegExp) => said.some((word) => does?.test(word));
  if (says(known.delete)) return 'delete';
  if (says(known.decides)) return 'decides';
  if (known.publish?.test(sub)) return 'publish';
  if (known.unsure?.test(sub)) return 'unsure';
  if (known.look?.test(sub) || isFlag(sub)) return null;
  return known.run?.test(sub) ? undefined : known.rest;
}

/** Whether a request sends something: another method than GET, or something to go with it. */
function requestRisk({ id, words }: Simple): ShellRisk | null {
  const at = words.findIndex((word) =>
    /^(?:-[a-zA-Z]*X|--request|--method|-[Mm]ethod)$/.test(word),
  );
  const glued = words.map((word) => /^(?:-X|--request=|--method=)([A-Za-z]+)$/.exec(word)?.[1]);
  const method = (
    (at >= 0 ? words[at + 1] : glued.find(Boolean)) ??
    words.find((word) => /^(?:GET|HEAD|POST|PUT|PATCH|DELETE)$/.test(word)) ??
    ''
  ).toUpperCase();
  if (method === 'DELETE') return 'delete';
  if (method !== '' && !/^(?:GET|HEAD|OPTIONS)$/.test(method)) return 'unsure';
  const sends =
    id === 'gh'
      ? /^(?:-[fF]|--field|--raw-field|--input)/
      : id === 'curl'
        ? /^(?:-(?!-)[a-zA-Z]*[dFT]|--data|--form|--upload-file|--json|-K|--config)/
        : /^(?:--post-|--body|-body$|-infile$|\w[\w-]*:?=)/i;
  return words.some((word) => sends.test(word)) ? 'unsure' : null;
}

function databaseRisk({ words, input }: Simple): ShellRisk | null {
  const text = [...words, input ?? ''].join(' ');
  if (/\b(?:delete\s+from|drop\s+\w+|truncate|flushall|flushdb)\b/i.test(text)) return 'delete';
  const isLook = /\b(?:select|explain|show|describe|pragma)\b|\\d|\.(?:tables|schema)\b/i.test(
    text,
  );
  const isChange = /\b(?:insert|update|alter|create|replace|grant|revoke|vacuum|set|del)\b/i;
  return isLook && !isChange.test(text) ? null : 'unsure';
}

/** A shell or an interpreter: by the code on its line, else by what its file and words are called. */
function scriptRisk(simple: Simple): ShellRisk | null {
  const { text, file, module, rest } = scriptOf(simple);
  // PowerShell takes a script in letters nobody reads: `-EncodedCommand cgBtAA==`.
  const isHidden = (word: string) => /^-e(?:c|n\w*)?$/i.test(word);
  if (/^(?:pwsh|powershell)$/.test(simple.id) && simple.words.some(isHidden)) return 'unsure';
  if (text !== null) return mayChange(text) ? 'unsure' : null;
  if (module !== null) return namedRisk([module], rest);
  // With neither, it runs what it is fed, which nothing here shows; `node $file` runs any.
  return file === null || !isNamed(file) ? 'unsure' : namedRisk([file], rest);
}

/** What names a command beside its program: `build` of `npm run build`, all of `make`'s targets. */
function ownWords({ id, words }: Simple): readonly string[] {
  if (TARGETS.test(id)) return words.filter((word) => !isFlag(word));
  if (!WITH_SUBCOMMAND.has(id)) return [];
  const own = words.slice(0, /^(?:run|exec|x|tool)$/.test(words[0] ?? '') ? 2 : 1);
  return own.filter((word) => !isFlag(word));
}

/** Told to send, as `prisma migrate dev` is; not `-configuration Release`, which is only how. */
const isToldToSend = (given: readonly string[]) =>
  given.some((word, at) => {
    if (isFlag(word)) return SENDING.test(word);
    const isManner = /^(?:.*:)?release$/i.test(word) && isFlag(given[at - 1] ?? '');
    return isSaying(word) && !isManner && hasWord([word], SENDS);
  });

/** By what a command is called and given, for one that no table here knows. */
function namedRisk(names: readonly string[], given: readonly string[]): ShellRisk | null {
  if (hasWord(names, DESTROYS) || hasWord(names, SENDS)) return 'unsure';
  if (names.some((name) => CHECKS.test(name))) return null;
  return hasWord(given, DESTROYS) || isToldToSend(given) ? 'unsure' : null;
}

/** `: > a.log` leaves nothing of what was in the file. */
export const isEmptying = ({ id, words, writes }: Simple) =>
  writes.length > 0 && (/^(?::|true)$/.test(id) || (id === 'cat' && words.join() === '/dev/null'));

const isInPlace = ({ id, words }: Simple) =>
  (/^g?sed$/.test(id) && words.some((word) => /^-[a-zA-Z]*i|^--in-place/.test(word))) ||
  (/^(?:perl|ruby)$/.test(id) && words.some((word) => /^-[a-z]*i(?:\.\w+)?[a-z]*$/.test(word)));

/** The files a command names after its script: `sed -e s/a/b/ a.ts`, `awk -F , '{print}' a`. */
export function pastScript({ id, words }: Simple): string[] {
  const files: string[] = [];
  let hasScript = false;
  words.forEach((word, at) => {
    const before = words[at - 1] ?? '';
    if (/^(?:-[a-zA-Z]*e|--expression)$/.test(before)) hasScript = true;
    else if (isFlag(word) || word === '') return;
    else if (!/^g?awk$/.test(id) || !/^-[Fv]$/.test(before)) files.push(word);
  });
  return hasScript ? files : files.slice(1);
}

/** The files a command that otherwise only looks writes: `sed -i`, `tee`, `cat > a.ts`. */
export function editsOf(simple: Simple): readonly string[] {
  if (isInPlace(simple)) return pastScript(simple);
  if (/^(?:tee|sponge)$/.test(simple.id)) {
    const files = simple.words.filter((word) => !isFlag(word) && !word.startsWith('/dev/'));
    return [...files, ...simple.writes];
  }
  return simple.writes.length > 0 && looksOf(simple) !== null ? simple.writes : [];
}

/** Asked for its version or its options, a program does no more; a script may not know the word. */
const isAsking = ({ id, words }: Simple) =>
  words.length === 1 &&
  (/^(?:--?version|--help|-V)$/.test(words[0] ?? '') ||
    (words[0] === '-v' && (INTERPRETERS.test(id) || /^(?:p?npm|yarn|bun)$/.test(id)))) &&
  !id.includes('.') &&
  namedRisk([id], []) === null;

/** A longer word is not looked through for them: as far as anybody can tell, it has one. */
const MAX_LOOKED_AT = 10_000;
/** What makes a program that otherwise only looks write a file or start another program. */
const ACTS: Readonly<Record<string, RegExp>> = {
  // `awk '{print > $1}'`, `sed -n '1,5w out.txt'`.
  awk: /\bsystem\s*\(|\bprintf?\b[^;}]*[>|]|\bgetline\b|^(?:-i)?inplace$/,
  gawk: /\bsystem\s*\(|\bprintf?\b[^;}]*[>|]|\bgetline\b|^(?:-i)?inplace$/,
  sed: /(?:^|[;{}\d$/])\s*w\s+\S/,
  gsed: /(?:^|[;{}\d$/])\s*w\s+\S/,
  find: /^-(?:delete|exec|ok|fprint|fls)/,
  fd: /^(?:-[a-zA-Z]*[xX]|--exec)/,
  go: /^-w$/,
  // It gives the computer another name.
  hostname: /^[^-]/,
  rg: /^--pre(?:=|$)/,
  sort: /^(?:-[a-zA-Z]*o|--output)/,
  tmux: /^;$/,
  tree: /^-o$/,
  xxd: /^-r/,
  yq: /^(?:-[a-zA-Z]*i|--inplace)/,
};

/** `date -s …` and `date 010203042026` set the clock; behind these stands a time to tell. */
const TELLS_TIME = /^(?:-[a-zA-Z]*[drfvz]|--(?:date|reference))$/;
const setsClock = (words: readonly string[]) =>
  words.some(
    (word, at) =>
      /^(?:-u?s|--set\b)/.test(word) ||
      (/^\d[\d.:/-]{7,}$/.test(word) && !TELLS_TIME.test(words[at - 1] ?? '')),
  ) && !words.some((word) => /^-[a-zA-Z]*j/.test(word));

/** What a command looks at when all it does is look, whatever becomes of its output. */
function looksOf(simple: Simple): ShellLook | null {
  const { id, words, runs } = simple;
  if (isAsking(simple)) return 'other';
  if (runs.length > 0) {
    // A look at another computer or into a container is not one more look around here.
    return id === 'find' && runs.every(isQuiet) && !words.includes('-delete') ? 'search' : null;
  }
  if (id === 'git') return gitLooks(words) ? 'git' : null;
  const acts = ACTS[id];
  if (acts && words.some((word) => word.length > MAX_LOOKED_AT || acts.test(word))) return null;
  if (SUBCOMMANDS[id]) {
    const isLook = SUBCOMMANDS[id].look?.test(subcommandOf(simple));
    return isLook && subcommandRisk(simple) === null ? 'other' : null;
  }
  if (isInPlace(simple)) return null;
  if (id === 'date' && setsClock(words)) return null;
  // `nc -z` only asks whether somebody listens.
  if (/^(?:nc|ncat|netcat)$/.test(id)) {
    return words.some((word) => /^-[a-zA-Z]*z/.test(word)) ? 'other' : null;
  }
  // `uniq a b` writes the second.
  if (id === 'uniq' && words.filter((word) => !isFlag(word)).length > 1) return null;
  // `kill -0` asks whether it still runs.
  if (id === 'kill') return words[0] === '-0' ? 'other' : null;
  if (READERS.has(id)) return 'read';
  if (SEARCHERS.has(id)) return 'search';
  return LOOKERS.has(id) ? 'other' : null;
}

/** The longest name a file has on any system; a longer word is not looked at for one. */
const MAX_NAME_CHARS = 255;
const isSettings = (name: string) => name.length <= MAX_NAME_CHARS && SETTINGS.test(name);

/** Whether it only prepares for the commands beside it; a script it runs may do anything. */
export const isSetup = ({ id, words: [file = ''] }: Simple) =>
  SETUP.has(id) && (!SOURCING.test(id) || isSettings(programOf(file)));

const isQuiet = (simple: Simple) => isSetup(simple) || lookOf(simple) !== null;

/** What a command looks at; null for one that does anything else. */
export function lookOf(simple: Simple): ShellLook | null {
  return simple.writes.length > 0 ? null : looksOf(simple);
}

/** A name that says which file it is: no variable, no pattern. */
const isPlain = (file: string) => /^[^$*?`{}|]+$/.test(file) && file !== '-';

/** What is changed inside a container, and whatever more than a look goes to another computer. */
function riskAway(id: string, inner: Simple): ShellRisk | null {
  if (id === 'find') return null;
  const isAway = id === 'ssh' || id === 'kubectl';
  return editsOf(inner).length > 0 || (isAway && !isQuiet(inner)) ? 'unsure' : null;
}

export function riskOf(simple: Simple): ShellRisk | null {
  const { id, program, words, runs, launcher } = simple;
  if (id === '') return 'unsure';
  if (DELETERS.has(id) || isEmptying(simple)) return 'delete';
  if (SETUP.has(id)) {
    if (SOURCING.test(id) && !isSetup(simple) && !isNamed(programOf(words[0] ?? '$')))
      return 'unsure';
    return SOURCING.test(id) || /^(?:trap|alias|function)$/.test(id) ? namedRisk(words, []) : null;
  }
  const edits = editsOf(simple);
  if (edits.length > 0 || isInPlace(simple)) {
    return edits.length > 0 && edits.every(isPlain) ? null : 'unsure';
  }
  if (id === 'find' && words.includes('-delete')) return 'delete';
  if (runs.length > 0) return worst(runs.map((each) => riskOf(each) ?? riskAway(id, each)));
  if (looksOf(simple) !== null) return null;
  if (id === 'git') return gitRisk(words);
  if (STOPPERS.has(id)) return 'decides';
  if (id === 'gh' && words[0] === 'api') return requestRisk(simple);
  if (FETCHERS.has(id)) return requestRisk(simple);
  if (DATABASES.has(id)) return databaseRisk(simple);
  // A variable for a program, a pattern of a program that may start others, a way onto another
  // computer: nothing here tells what it does.
  const isOpenEnded = [CHANGERS, SEARCHERS, READERS, LOOKERS].some((known) => known.has(id));
  if (/^\$/.test(program) || id === 'ssh' || isOpenEnded) return 'unsure';
  if (SHELLS.has(id) || INTERPRETERS.test(id)) return scriptRisk(simple);
  const known = subcommandRisk(simple);
  if (known !== null && known !== undefined) return known;
  return namedRisk([launcher, program, ...ownWords(simple)], words);
}
