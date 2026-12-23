// What a script says of itself before it does anything, in its first comment or docstring: one
// sentence, for the line of the command that runs it. Only what is surely a sentence is taken: a
// comment may as well be a line of code put out of use, which nobody ran.

/** So far into a script a word about the whole of it stands, if there is one. */
const MAX_LINES = 60;
const MAX_LINE_CHARS = 1000;
const MAX_CHARS = 160;
/** What stands before the work of any script: the modules it needs, how it is to fail. */
const PREPARES =
  /^(?:import\b|from\s+\S+\s+import\b|export\s|require\b|use\s|using\s|set\s+[-+]|cd\s|['"]use strict['"]|(?:const|let|var)\s.*\b(?:require|import)\s*\()/;
/** A list of names an import goes on with in the lines below it. */
const OPENS = /[({][^)}]*$/;
const CLOSES = /[)}]/;
const LINE_COMMENT = /^(?:#+|\/\/+|--)/;
const DOCSTRING = /^[a-z]{0,2}("""|''')/i;
/** Comments that programs read: how the file is run, encoded and checked. */
const FOR_PROGRAMS =
  /^(?:!|-\*-|(?:file)?(?:en)?coding[:=]|vim?:|type:|noqa|nosec|pylint|ruff:|fmt:|mypy:|flake8|isort|eslint|biome|prettier|jshint|globals?\s|shellcheck|@ts-|@jsx|\/?\s*<reference|frozen_string_literal|(?:end)?region\b|copyright\b|spdx-)/i;
/** `Count the lines`, `數一數行數`; not `git push`, `Remove-Item x`, `Rscript a.R` or `A = 1`. */
const SENTENCE =
  /^(?:(?:\p{Lu}\p{Ll}+(?:['’]\p{Ll}+)?|A|I)[,:]?\s+["'“‘(]?[\p{L}\p{N}][\p{L}\p{N}'’-]*["'”’)]?[.,:;!?]*(?:\s|$)|[\p{sc=Han}\p{sc=Hiragana}\p{sc=Katakana}\p{sc=Hangul}])/u;
/** Drawn around a heading: `---- Setup ----`. */
const RULE = /^[\s\-=*#~_─━]+|[\s\-=*#~_─━]+$/g;
const ENDS = /[。！？]|[.!?](?=\s|$)/g;
/** A dot behind these ends no sentence, nor does one behind a number: `1. Count`. */
const GOES_ON = /(?:^|[\s(])(?:e\.g|i\.e|etc|vs|cf|no|\d+|[a-z])$/i;

interface Comment {
  lines: readonly string[];
  /** The line behind it. */
  next: number;
}

const trimmed = (line = '') => line.replace(/\s+/g, ' ').replace(RULE, '');
/** Whether a line of a comment is for a person to read. */
const isSaid = (line = '') => /\p{L}{2}/u.test(line) && !FOR_PROGRAMS.test(line);

/** Everything up to the sign that closes it, on this line or one below. */
function enclosed(lines: readonly string[], at: number, open: string, close: string): Comment {
  const found: string[] = [];
  let rest = (lines[at] ?? '').trim().slice(open.length);
  let next = at + 1;
  while (!rest.includes(close) && next < lines.length) {
    found.push(rest);
    rest = lines[next] ?? '';
    next += 1;
  }
  return { lines: [...found, rest.split(close, 1)[0] ?? ''], next };
}

/** The comment that begins on this line, lines of it below included; null where code stands. */
function commentAt(lines: readonly string[], at: number): Comment | null {
  const line = (lines[at] ?? '').trim();
  if (line.startsWith('/*')) return enclosed(lines, at, '/*', '*/');
  const [open, quotes] = DOCSTRING.exec(line) ?? [];
  if (open && quotes) return enclosed(lines, at, open, quotes);
  const isComment = (each = '') => LINE_COMMENT.test(each.trim());
  let next = at;
  while (isComment(lines[next])) next += 1;
  if (next === at) return null;
  const found = lines.slice(at, next).map((each) => each.trim().replace(LINE_COMMENT, '').trim());
  return { lines: found, next };
}

/** The first sentence of a line; '' where it does not surely begin with one. */
function sentenceOf(line: string, goesOn: boolean): string {
  if (!SENTENCE.test(line) || /[;{]$/.test(line)) return '';
  const end = [...line.matchAll(ENDS)].find(({ index }) => !GOES_ON.test(line.slice(0, index)));
  const until = end ? end.index + (/[.。]/.test(end[0]) ? 0 : 1) : line.length;
  const sentence = line.slice(0, Math.min(until, MAX_CHARS)).replace(/[\s:：,，;；]+$/, '');
  return until > MAX_CHARS || (!end && goesOn) ? `${sentence}…` : sentence;
}

/** What a script says first of what it is for; '' when it begins without a word. */
export function aboutOf(script: string): string {
  const lines = script.split('\n', MAX_LINES).map((line) => line.slice(0, MAX_LINE_CHARS));
  for (let at = 0; at < lines.length; ) {
    const comment = commentAt(lines, at);
    if (comment) {
      const said = comment.lines.map(trimmed);
      const first = said.findIndex(isSaid);
      // What the lines below it say may be anything: no more is taken than the first one.
      if (first >= 0) return sentenceOf(said[first] ?? '', isSaid(said[first + 1]));
      at = comment.next;
      continue;
    }
    const line = (lines[at] ?? '').trim();
    if (line !== '' && !PREPARES.test(line)) return '';
    at += 1;
    if (!OPENS.test(line)) continue;
    while (at < lines.length && !CLOSES.test(lines[at] ?? '')) at += 1;
    at += 1;
  }
  return '';
}
