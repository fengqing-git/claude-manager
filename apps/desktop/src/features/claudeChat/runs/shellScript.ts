// What a program is told to run by a script, as far as its words tell: the text given on the line
// or by a heredoc, the file, or the module.
import { baseName } from '@/lib/paths';
import { isFlag, SHELLS, type Simple } from './shellSimples';

export interface Script {
  /** The code itself, when the line holds it. */
  text: string | null;
  file: string | null;
  /** `python3 -m pytest`. */
  module: string | null;
  /** What the script was given. */
  rest: readonly string[];
}

/** Whether a script's name says which one it is: no variable, no pattern. */
export const isNamed = (file: string) => !/^[$*]/.test(baseName(file));

/** Flags of an interpreter's own that take a value. */
const WITH_VALUE = /^(?:-[WXr]|--require|--import|--loader|--env-file)$/;
/** PowerShell's, written in any case: `-ExecutionPolicy Bypass -File a.ps1`. */
const POWERSHELL_VALUE =
  /^-(?:ExecutionPolicy|ex|ep|WindowStyle|WorkingDirectory|wd|Version|(?:In|Out)putFormat)$/i;

/** The flag that hands an interpreter its code: `-c`, `-e`, `-ne`, `--eval`. */
function codeFlagOf(id: string): RegExp | null {
  // A shell's own code was read with the line; `-e` only makes it stop at a failure.
  if (SHELLS.has(id)) return null;
  if (/^py/.test(id)) return /^-[a-zA-Z]*c$/;
  return id === 'php' ? /^-r$/ : /^(?:-[a-zA-Z]*[eEp]|--eval|--print)$/;
}

export function scriptOf({ id, words, input }: Simple): Script {
  const code = codeFlagOf(id);
  const withValue = /^(?:pwsh|powershell)$/.test(id) ? POWERSHELL_VALUE : WITH_VALUE;
  const none: Script = { text: null, file: null, module: null, rest: [] };
  for (let at = 0; at < words.length; at += 1) {
    const word = words[at] ?? '';
    const next = words[at + 1];
    if (word === '-m' && next !== undefined) {
      return { ...none, module: next, rest: words.slice(at + 2) };
    }
    if (code?.test(word) && next !== undefined) {
      return { ...none, text: next, rest: words.slice(at + 2) };
    }
    // `python3 - a b` reads the script it is handed, and gives it both words; `bash - a` runs a.
    if (word === '-' && !SHELLS.has(id)) {
      return { ...none, text: input, rest: words.slice(at + 1) };
    }
    if (withValue.test(word)) at += 1;
    else if (!isFlag(word)) return { ...none, file: word, rest: words.slice(at + 1) };
  }
  return { ...none, text: input };
}

const DELETES =
  /\bos\.(?:remove|removedirs)\b|\brmtree\b|\b(?:unlink|rmdir)\b|\b(?:rm|rmdir|unlink|remove|emptyDir)Sync\b|\bfs(?:\.promises|p)?\.(?:rm|rmdir|unlink)\b|\bFileUtils\.rm|\bFile\.delete\b|\bsend2trash\b|\brm\s+-|\brm\s*\(|\bdelete\s+from\b|\bdrop\s+(?:table|database|index|schema|view)\b|\btruncate\s+table\b/i;
const STARTS_OTHERS =
  /\bsubprocess\b|\bos\.(?:system|popen|exec\w*|spawn\w*|kill|killpg)\b|\bchild_process\b|\b(?:exec|spawn)(?:File)?Sync\b|(?<![.\w])(?:exec|eval|system|spawn|Popen)\s*\(|\bprocess\.kill\b/;
const WRITES =
  /\bos\.(?:rename|replace|chmod|truncate)\b|\bshutil\.|\.write_(?:text|bytes)\(|\b(?:write|append|copy|rename|truncate)File(?:Sync)?\b|\brenameSync\b|\bcreateWriteStream\b|\bopen\([^)\n]{0,300},\s*(?:mode\s*=\s*)?['"][rb]*[wax+][^'"]*['"]|\bfile_put_contents\b|\b(?:File|Bun|Deno)\.(?:write|remove)|\binsert\s+into\b|\bupdate\s+\w+\s+set\b/i;
const SENDS =
  /\b(?:requests|httpx|axios)\.(?:post|put|patch|delete)\b|\bsmtplib\b|\bmethod\s*[:=]\s*['"](?:POST|PUT|PATCH|DELETE)\b|\.(?:post|put|patch)\(\s*['"`]https?:/i;

/** Whether code on the line may delete, write, send or start anything. */
export function mayChange(text: string): boolean {
  return [DELETES, STARTS_OTHERS, WRITES, SENDS].some((each) => each.test(text));
}

/** A call that deletes, as `os.remove('a')` is; not a word about it. */
const DELETING =
  /(?:\bos\.(?:remove|removedirs|rmdir|unlink)|\brmtree|\.(?:unlink|rmdir)|\b(?:rm|rmdir|unlink|remove|emptyDir)Sync|\bfs(?:\.promises|p)?\.(?:rm|rmdir|unlink)|\bFileUtils\.rm\w*|\bFile\.delete)\s*\(/;
/** What code only quotes or remarks. One left open goes to where its kind ends at the latest. */
const TEXTS =
  /""".*?(?:"""|$)|'''.*?(?:'''|$)|`(?:[^`\\]|\\.)*`?|"(?:[^"\\\n]|\\.)*"?|'(?:[^'\\\n]|\\.)*'?|\/\*.*?(?:\*\/|$)|(?:#|\/\/)[^\n]*/gs;
const MAX_STATEMENTS = 5;

/** The statements of such code that delete, as it writes them: none that it only has in a text. */
export function deletingStatements(code: string): readonly string[] {
  const bare = code.replace(TEXTS, (text) => text.replace(/[^\n]/g, ' '));
  const found: string[] = [];
  let from = 0;
  for (const part of bare.split(/[\n;]/)) {
    if (DELETING.test(part)) found.push(code.slice(from, from + part.length).trim());
    from += part.length + 1;
  }
  return found.slice(0, MAX_STATEMENTS);
}
