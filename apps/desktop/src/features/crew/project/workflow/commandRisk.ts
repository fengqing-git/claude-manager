// What a command the person sets would run that crew members can change: it runs as the person,
// in the project's folder, which accounts write to, as they do to every folder shared with them.
// A read of the command's words, not a promise: a script may run further files of its own.
import { isWithin } from '@/lib/paths';

export type CommandRisk =
  /** A file in a folder an account may write to. */
  | { kind: 'file'; word: string; folder: string }
  /** A tool that does what files in the project say, such as `make` or `npm run`. */
  | { kind: 'runner'; word: string }
  /** `git` or `gh`, which run the repository's hooks and settings. */
  | { kind: 'git'; word: string }
  /** A file inside a task's worktree, which is its member's own. */
  | { kind: 'worktree'; word: string };

const OPERATORS = ';|&()<>';
const SCRIPT = /\.(?:sh|bash|zsh|command|py|rb|js|mjs|cjs|ts|mts|pl|php|ps1|bat|cmd)$/i;
const RUNNERS = new Set([
  'make',
  'gmake',
  'npm',
  'pnpm',
  'yarn',
  'just',
  'task',
  'rake',
  'cargo',
  'gradle',
  'mvn',
  'composer',
  'poetry',
  'tox',
  'nox',
  'mage',
]);
const SHELLS = new Set(['sh', 'bash', 'zsh', 'dash']);
/** Case does not matter on the Mac's or Windows' usual disks. */
const GIT = /^(?:git|gh)(?:\.exe)?$/i;
/** The same inside `$(…)` or backquotes, where it is no word of its own. */
const SUBSTITUTED_GIT = /(?:\$\(|`)\s*(?:[^\s`()]*[\\/])?(git|gh)(?:\.exe)?(?=[\s)`]|$)/gi;
/** Runners only with this subcommand; otherwise they run the file named. */
const TASK_COMMANDS: Readonly<Record<string, string>> = { bun: 'run', deno: 'task' };
const INTERPRETERS = new Set([
  ...SHELLS,
  'python',
  'python3',
  'node',
  'ruby',
  'perl',
  'php',
  'deno',
  'bun',
  'tsx',
  'ts-node',
  'pwsh',
  'powershell',
]);
const ASSIGNMENT = /^[A-Za-z_]\w*=/;

/** A shell command's words with their quotes taken off; each operator is a word of its own. */
export function wordsOf(command: string): string[] {
  const words: string[] = [];
  let word: string | null = null;
  let quote: string | null = null;
  const end = () => {
    if (word !== null) words.push(word);
    word = null;
  };
  for (let at = 0; at < command.length; at += 1) {
    const char = command.charAt(at);
    const next = command.charAt(at + 1);
    // Only before what a shell would otherwise read: a Windows path keeps its backslashes.
    if (char === '\\' && quote !== "'" && next !== '' && ' \\"\''.includes(next)) {
      word = (word ?? '') + next;
      at += 1;
    } else if (quote !== null) {
      if (char === quote) quote = null;
      else word = (word ?? '') + char;
    } else if (char === '"' || char === "'") {
      quote = char;
      word ??= '';
    } else if (/\s/.test(char)) {
      end();
    } else if (OPERATORS.includes(char)) {
      end();
      words.push(char);
    } else {
      word = (word ?? '') + char;
    }
  }
  end();
  return words;
}

/** The simple commands of a line, without the files they write their output to. */
function simpleCommands(words: readonly string[]): string[][] {
  const commands: string[][] = [[]];
  let skips = false;
  for (const word of words) {
    if (word === '<' || word === '>') {
      skips = true;
    } else if (word.length === 1 && OPERATORS.includes(word)) {
      commands.push([]);
      skips = false;
    } else if (skips) {
      skips = false;
    } else {
      commands.at(-1)?.push(word);
    }
  }
  return commands.filter((each) => each.length > 0);
}

const programName = (word: string) => word.split(/[\\/]/).at(-1) ?? word;
const isAbsolute = (path: string) => /^(?:\/|[A-Za-z]:[\\/])/.test(path);

/** `path` without `.` and `..` parts. */
function normalized(path: string): string {
  const separator = /^[A-Za-z]:/.test(path) ? '\\' : '/';
  const [root = '', ...rest] = path.split(/[\\/]/);
  const parts: string[] = [];
  for (const part of rest) {
    if (part === '..') parts.pop();
    else if (part !== '' && part !== '.') parts.push(part);
  }
  return [root, ...parts].join(separator) || '/';
}

/** The path a word names, from the project's folder; null when a variable hides where. */
function resolve(word: string, project: string): string | null {
  const home = /^(?:\/Users\/[^/]+|\/home\/[^/]+|[A-Za-z]:\\Users\\[^\\]+)/.exec(project)?.[0];
  const opened = word
    .replace(/^\$\{?CM_PROJECT_DIR\}?/, project)
    .replace(/^(?:~|\$HOME|\$\{HOME\})(?=$|[\\/])/, home ?? '~');
  if (opened.startsWith('~') || opened.includes('$')) return null;
  return normalized(isAbsolute(opened) ? opened : `${project}/${opened}`);
}

/** Whether a word, where it stands, names a file the command reads or runs. */
function namesFile(word: string, isProgram: boolean): boolean {
  if (word.includes('://') || word.startsWith('-')) return false;
  if (isProgram) return /[\\/]/.test(word);
  return /^(?:\.{1,2}[\\/]|\/|~|\$|[A-Za-z]:\\)/.test(word) || SCRIPT.test(word);
}

function risksOf(words: readonly string[], folders: readonly string[]): CommandRisk[] {
  const [project] = folders;
  if (project === undefined) return [];
  const risks: CommandRisk[] = [];
  const file = (word: string) => {
    if (/^\$\{?CM_WORKTREE\}?/.test(word)) {
      risks.push({ kind: 'worktree', word });
      return;
    }
    const path = resolve(word, project);
    // The most specific folder around it names it best.
    const folder = path
      ? folders.filter((each) => isWithin(path, each)).toSorted((a, b) => b.length - a.length)[0]
      : undefined;
    if (folder !== undefined) risks.push({ kind: 'file', word, folder });
  };
  for (const command of simpleCommands(words)) {
    const start = command.findIndex((word) => !ASSIGNMENT.test(word));
    const [program = '', ...rest] = start < 0 ? [] : command.slice(start);
    const name = programName(program);
    const first = rest.find((word) => !word.startsWith('-'));
    if (SHELLS.has(name)) {
      const flag = rest.findIndex((word) => /^-[a-z]*c$/.test(word));
      const inner = flag < 0 ? undefined : rest[flag + 1];
      if (inner !== undefined) {
        risks.push(...risksOf(wordsOf(inner), folders));
        continue;
      }
    }
    const isModule = INTERPRETERS.has(name) && rest.includes('-m');
    if (RUNNERS.has(name) || isModule || (first !== undefined && TASK_COMMANDS[name] === first)) {
      risks.push({ kind: 'runner', word: [name, first].filter(Boolean).join(' ') });
    }
    if (GIT.test(name)) risks.push({ kind: 'git', word: name });
    if (namesFile(program, true)) file(program);
    for (const word of rest) {
      const value = /^--?[\w-]+=(.+)$/.exec(word)?.[1] ?? word;
      // What an interpreter is given first is its script, whatever it is called.
      const isScript = !isModule && INTERPRETERS.has(name) && word === first && /[\\/.]/.test(word);
      if (isScript || (!(isModule && word === first) && namesFile(value, false))) file(value);
    }
  }
  return risks;
}

/**
 * What `command` would run that crew members can change; `folders` are those they write to, the
 * project's own first, where the command runs.
 */
export function commandRisks(command: string, folders: readonly string[]): CommandRisk[] {
  const seen = new Set<string>();
  const substituted: CommandRisk[] = Array.from(
    folders.length > 0 ? command.matchAll(SUBSTITUTED_GIT) : [],
    (found) => ({ kind: 'git', word: found[1] ?? 'git' }),
  );
  return [...risksOf(wordsOf(command), folders), ...substituted].filter((risk) => {
    const key = `${risk.kind}\n${risk.word}`;
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
}
