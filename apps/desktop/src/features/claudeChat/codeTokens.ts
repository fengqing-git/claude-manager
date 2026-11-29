import { type Emit, GENERIC, LANGUAGES, type LanguageSpec, type Sink } from './codeLanguages';
import { shellTokens } from './codeShell';

export type CodeTokenKind =
  | 'plain'
  | 'keyword'
  | 'string'
  | 'number'
  | 'comment'
  | 'title'
  | 'attr'
  | 'meta'
  | 'type'
  | 'inserted'
  | 'deleted'
  | 'hunk';

export interface CodeToken {
  kind: CodeTokenKind;
  text: string;
}

const MAX_CHARS = 100_000;
const MAX_JSON_GUESS = 20_000;

const PLAIN = new Set(['text', 'txt', 'plain', 'plaintext', 'output', 'log']);
const SHELL = new Set(['sh', 'bash', 'zsh', 'shell', 'fish', 'ksh']);
const SESSION = new Set(['console', 'shellsession', 'terminal', 'sh-session']);
const DIFF = new Set(['diff', 'patch']);

const CALL_AFTER = /[ \t]*(?:!|::<[^()\n]{0,60}>)?[ \t]*\(/y;
const DEFINED_AFTER = /(?:^|[^\w$])(?:fn|function|def|func|fun)[ \t]+$/;

const HUNK = /^@@ -\d+(?:,(\d+))? \+\d+(?:,(\d+))? @@/;
const DIFF_META =
  /^(?:diff |index |--- |\+\+\+ |new file mode|deleted file mode|old mode|new mode|similarity index|rename from|rename to|Binary files)/;
const HUNK_LINE = /^@@ [^\n]*@@/m;
const CHANGE_LINE = /^(?:\+(?!\+\+ )|-(?!-- ))/m;

class TokenList implements Sink {
  readonly tokens: CodeToken[] = [];

  push(kind: CodeTokenKind, text: string): void {
    if (text === '') return;
    const last = this.tokens[this.tokens.length - 1];
    if (last?.kind === kind) last.text += text;
    else this.tokens.push({ kind, text });
  }

  scan(text: string, spec: LanguageSpec): void {
    scanRules(text, spec, this);
  }
}

const scanners = new WeakMap<LanguageSpec, RegExp>();

function scannerOf(spec: LanguageSpec): RegExp {
  let scanner = scanners.get(spec);
  if (!scanner) {
    scanner = new RegExp(spec.rules.map(([, source]) => `(${source})`).join('|'), 'g');
    scanners.set(spec, scanner);
  }
  return scanner;
}

function ruleOf(spec: LanguageSpec, match: RegExpExecArray): Emit {
  for (let group = 1; group < match.length; group += 1) {
    if (match[group] !== undefined) return spec.rules[group - 1]?.[0] ?? 'plain';
  }
  return 'plain';
}

function isPascalCase(word: string): boolean {
  return /^[A-Z]/.test(word) && /[a-z]/.test(word) && !/[_$]/.test(word);
}

function wordKind(code: string, start: number, word: string, spec: LanguageSpec): CodeTokenKind {
  const key = spec.ignoreCase ? word.toLowerCase() : word;
  const before = code[start - 1];
  // `token.type`, `p->type` and `--package` are names that only look like keywords.
  const member = before === '.' || before === '-' || (before === '>' && code[start - 2] === '-');
  if (!member && spec.types?.has(key)) return 'type';
  if (!member && spec.keywords?.has(key)) return 'keyword';
  CALL_AFTER.lastIndex = start + word.length;
  if (CALL_AFTER.test(code)) return 'title';
  if (DEFINED_AFTER.test(code.slice(Math.max(0, start - 12), start))) return 'title';
  if (spec.pascalTypes && isPascalCase(word)) return 'type';
  return 'plain';
}

function scanRules(code: string, spec: LanguageSpec, sink: Sink): void {
  let position = 0;
  for (const match of code.matchAll(scannerOf(spec))) {
    const text = match[0];
    if (text === '') continue;
    if (match.index > position) sink.push('plain', code.slice(position, match.index));
    const emit = ruleOf(spec, match);
    if (emit === 'word') sink.push(wordKind(code, match.index, text, spec), text);
    else if (typeof emit === 'function') emit(text, sink);
    else sink.push(emit, text);
    position = match.index + text.length;
  }
  if (position < code.length) sink.push('plain', code.slice(position));
}

/** One token per line. Hunk line counts tell a removed `-- x` line from a `--- a/x` header. */
function diffTokens(code: string): CodeToken[] {
  const tokens: CodeToken[] = [];
  let oldLeft = 0;
  let newLeft = 0;
  for (const line of code.split(/(?<=\n)/)) {
    if (line === '') continue;
    let kind: CodeTokenKind = 'plain';
    if ((oldLeft > 0 || newLeft > 0) && !line.startsWith('diff ')) {
      if (line.startsWith('+')) {
        kind = 'inserted';
        newLeft -= 1;
      } else if (line.startsWith('-')) {
        kind = 'deleted';
        oldLeft -= 1;
      } else if (line.startsWith('\\')) kind = 'meta';
      else {
        oldLeft -= 1;
        newLeft -= 1;
      }
    } else if (line.startsWith('@@')) {
      kind = 'hunk';
      const counts = HUNK.exec(line);
      oldLeft = counts ? Number(counts[1] ?? 1) : 0;
      newLeft = counts ? Number(counts[2] ?? 1) : 0;
    } else if (DIFF_META.test(line)) {
      kind = 'meta';
      oldLeft = 0;
      newLeft = 0;
    } else if (line.startsWith('+')) kind = 'inserted';
    else if (line.startsWith('-')) kind = 'deleted';
    tokens.push({ kind, text: line });
  }
  return tokens;
}

function isJson(text: string): boolean {
  try {
    JSON.parse(text);
    return true;
  } catch {
    return false;
  }
}

/** Language of an unlabeled fence, or '' when unsure. Only clear JSON, diffs and prompts count. */
export function detectLanguage(code: string): string {
  const trimmed = code.trim();
  if (trimmed.length <= MAX_JSON_GUESS && /^[[{]/.test(trimmed) && isJson(trimmed)) return 'json';
  if (trimmed.startsWith('diff --git ')) return 'diff';
  if (HUNK_LINE.test(code) && CHANGE_LINE.test(code)) return 'diff';
  return /^[$!] \S/.test(trimmed) ? 'console' : '';
}

/** First word of a fence info string: `rust title="x"`, `{.python}` and `rust,ignore` all work. */
function languageName(info: string): string {
  return /^[{.]*([^\s:,{}]*)/.exec(info.trim().toLowerCase())?.[1] ?? '';
}

/** Colours for a code block. Output is plain text pieces, so nothing here is ever parsed as markup. */
export function codeTokens(code: string, language: string): readonly CodeToken[] {
  if (code.length > MAX_CHARS) return [{ kind: 'plain', text: code }];
  const name = languageName(language) || detectLanguage(code);
  if (name === '' || PLAIN.has(name)) return [{ kind: 'plain', text: code }];
  if (DIFF.has(name)) return diffTokens(code);
  const list = new TokenList();
  if (SHELL.has(name) || SESSION.has(name)) shellTokens(code, list, SESSION.has(name));
  else list.scan(code, LANGUAGES.get(name) ?? GENERIC);
  return list.tokens;
}
