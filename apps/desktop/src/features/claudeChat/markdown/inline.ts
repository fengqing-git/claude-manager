import { urlLength, webUrl } from '../fileLinks';

// Inline Markdown the CommonMark way where models lean on it: code spans of any backtick length
// that win over everything else, backslash escapes, bold, italic, strikethrough and links whose
// text holds more of the same. Bare web addresses are found first so that markup never cuts
// through one. Emphasis stays within a line, which keeps every search linear.

export type Inline =
  | { kind: 'text'; text: string }
  | { kind: 'code'; text: string }
  | { kind: 'url'; url: string }
  | { kind: 'break' }
  | { kind: 'strong' | 'em' | 'strike'; children: Inline[] }
  | { kind: 'link'; destination: string; children: Inline[] };

type Wrapper = 'strong' | 'em' | 'strike';

/** Markup nested deeper than this reads as the text it is. */
const MAX_DEPTH = 6;
/**
 * Only the marks this reader acts on can be escaped, so Windows paths in running text
 * (`C:\Users\me\.claude`, `\\server\share`) keep every backslash.
 */
const ESCAPABLE = /[`*~[\]()|]/;
/**
 * A bare address ends where a sentence goes on: at full-width punctuation, at Chinese or Japanese
 * written right after it, at bold or strike marks, and before the `](` of a link whose text is the
 * address itself.
 */
const ADDRESS =
  /https?:\/\/(?:[^\s<>"`\]*~。，、；：！？「」『』（）【】《》〈〉…\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}]|\*(?!\*)|~(?!~)|\](?!\())+/uy;
/** After a folder of the path or a query's `=`, Chinese or Japanese names the page itself. */
const NAMES_PAGE = /^https?:\/\/(?:[^/]+\/.*\/|.*=)$/s;
const PAGE = /(?:[^\s<>"`\]*~。，、；：！？「」『』（）【】《》〈〉…]|\*(?!\*)|~(?!~)|\](?!\())+/y;
const MAX_ADDRESS_CHARS = 8192;
const DESTINATION =
  /\(\s*(<[^<>\n]*>|(?:[^\s()\\]|\\.|\((?:[^\s()\\]|\\.)*\))*)(?:\s+(?:"[^"\n]*"|'[^'\n]*'))?\s*\)/y;
/** The one tag models write for want of another way: a new line inside a table's cell. */
const BREAK = /<br\s*\/?>/iy;
/** Stands in for code, escapes and addresses while delimiters are matched: never one itself. */
const HIDDEN = '';

interface Atom {
  end: number;
  node: Inline;
}

interface Span {
  kind: Wrapper;
  from: number;
  to: number;
  end: number;
}

function runLength(text: string, at: number, character: string, limit = text.length): number {
  let end = at;
  while (end < limit && text[end] === character) end += 1;
  return end - at;
}

function isSpace(character: string | undefined): boolean {
  return character === undefined || /\s/.test(character);
}

/** A code span's text: line breaks read as spaces, and one padding space comes off each side. */
export function codeSpanText(raw: string): string {
  const text = raw.replace(/\n/g, ' ');
  const isPadded = text.length >= 2 && text.startsWith(' ') && text.endsWith(' ');
  return isPadded && text.trim() !== '' ? text.slice(1, -1) : text;
}

/** Every run of backticks, by length, in order. */
function backtickRuns(text: string): Map<number, number[]> {
  const runs = new Map<number, number[]>();
  for (let at = text.indexOf('`'); at !== -1; ) {
    const length = runLength(text, at, '`');
    const list = runs.get(length);
    if (list) list.push(at);
    else runs.set(length, [at]);
    at = text.indexOf('`', at + length);
  }
  return runs;
}

/** The bare address that starts at `index`, up to where the sentence around it goes on. */
function addressAt(text: string, index: number): string {
  ADDRESS.lastIndex = index;
  const address = ADDRESS.exec(text)?.[0] ?? '';
  if (!NAMES_PAGE.test(address)) return address.slice(0, MAX_ADDRESS_CHARS);
  PAGE.lastIndex = index + address.length;
  return (address + (PAGE.exec(text)?.[0] ?? '')).slice(0, MAX_ADDRESS_CHARS);
}

/** Code spans, escapes, bare addresses and a cell's line breaks, by where they start. */
function findAtoms(text: string, isCell: boolean): Map<number, Atom> {
  const atoms = new Map<number, Atom>();
  const runs = backtickRuns(text);
  const cursors = new Map<number, number>();
  /** The first run of exactly `length` backticks at or after `from`, or -1. */
  const closer = (from: number, length: number): number => {
    const list = runs.get(length) ?? [];
    let cursor = cursors.get(length) ?? 0;
    while (cursor < list.length && (list[cursor] ?? 0) < from) cursor += 1;
    cursors.set(length, cursor);
    return list[cursor] ?? -1;
  };
  let index = 0;
  while (index < text.length) {
    const character = text[index];
    if (character === '\\' && ESCAPABLE.test(text[index + 1] ?? '')) {
      atoms.set(index, { end: index + 2, node: { kind: 'text', text: text[index + 1] ?? '' } });
      index += 2;
    } else if (character === '`') {
      const length = runLength(text, index, '`');
      const close = closer(index + length, length);
      if (close === -1) {
        index += length;
      } else {
        const code = codeSpanText(text.slice(index + length, close));
        atoms.set(index, { end: close + length, node: { kind: 'code', text: code } });
        index = close + length;
      }
    } else if (
      character === 'h' &&
      (text.startsWith('http://', index) || text.startsWith('https://', index))
    ) {
      const candidate = addressAt(text, index);
      const length = urlLength(candidate);
      const url = webUrl(candidate.slice(0, length));
      if (url) atoms.set(index, { end: index + length, node: { kind: 'url', url } });
      index += Math.max(url ? length : candidate.length, 1);
    } else if (isCell && character === '<') {
      BREAK.lastIndex = index;
      const length = BREAK.exec(text)?.[0].length ?? 0;
      if (length > 0) atoms.set(index, { end: index + length, node: { kind: 'break' } });
      index += Math.max(length, 1);
    } else {
      index += 1;
    }
  }
  return atoms;
}

function hide(text: string, atoms: Map<number, Atom>): string {
  let masked = '';
  let position = 0;
  for (const [start, atom] of atoms) {
    masked += text.slice(position, start) + HIDDEN.repeat(atom.end - start);
    position = atom.end;
  }
  return masked + text.slice(position);
}

function matchBrackets(masked: string): Map<number, number> {
  const pairs = new Map<number, number>();
  const open: number[] = [];
  for (let index = 0; index < masked.length; index += 1) {
    if (masked[index] === '[') open.push(index);
    else if (masked[index] === ']') {
      const start = open.pop();
      if (start !== undefined) pairs.set(start, index);
    }
  }
  return pairs;
}

function appendNode(nodes: Inline[], node: Inline) {
  const last = nodes[nodes.length - 1];
  if (node.kind === 'text' && last?.kind === 'text') last.text += node.text;
  else nodes.push(node.kind === 'text' ? { ...node } : node);
}

class InlineReader {
  private readonly masked: string;
  private readonly brackets: Map<number, number>;

  constructor(
    private readonly text: string,
    private readonly atoms: Map<number, Atom>,
  ) {
    this.masked = hide(text, atoms);
    this.brackets = matchBrackets(this.masked);
  }

  read(start: number, end: number, depth: number): Inline[] {
    const nodes: Inline[] = [];
    // Where a search for each delimiter last came up empty: openers before it have no closer.
    const exhausted = new Map<string, number>();
    let plain = start;
    let lineEnd = -1;
    let index = start;
    const flush = (to: number) => {
      if (to > plain) appendNode(nodes, { kind: 'text', text: this.text.slice(plain, to) });
    };
    while (index < end) {
      const atom = this.atoms.get(index);
      const character = this.masked[index] ?? '';
      if (atom && atom.end <= end) {
        flush(index);
        appendNode(nodes, atom.node);
        index = atom.end;
        plain = index;
        continue;
      }
      if (depth < MAX_DEPTH && (character === '*' || character === '~')) {
        if (index > lineEnd) {
          const newline = this.masked.indexOf('\n', index);
          lineEnd = newline === -1 || newline > end ? end : newline;
        }
        const span = this.emphasis(index, lineEnd, exhausted);
        if (span) {
          flush(index);
          nodes.push({ kind: span.kind, children: this.read(span.from, span.to, depth + 1) });
          index = span.end;
          plain = index;
        } else {
          index += runLength(this.masked, index, character, end);
        }
        continue;
      }
      if (depth < MAX_DEPTH && character === '[') {
        const link = this.link(index, end, depth);
        if (link) {
          flush(index);
          nodes.push(link.node);
          index = link.end;
          plain = index;
          continue;
        }
      }
      index += 1;
    }
    flush(end);
    return nodes;
  }

  /** Bold, italic or strikethrough opening at `index`, closing before `limit`, its line's end. */
  private emphasis(index: number, limit: number, exhausted: Map<string, number>): Span | null {
    const { masked } = this;
    const character = masked[index] ?? '';
    const run = runLength(masked, index, character, limit);
    const size = character === '~' ? 2 : Math.min(run, 2);
    if ((character === '~' && run !== 2) || run > 3 || isSpace(masked[index + run])) return null;
    const key = `${character}${size}`;
    if (index < (exhausted.get(key) ?? -1)) return null;
    let at = index + run;
    while (at < limit) {
      if (masked[at] !== character) {
        at += 1;
        continue;
      }
      const length = runLength(masked, at, character, limit);
      const fits =
        character === '~' ? length === 2 : length >= size && !(size === 1 && length === 2);
      if (fits && !isSpace(masked[at - 1])) {
        const close = at + length - size;
        const kind: Wrapper = character === '~' ? 'strike' : size === 2 ? 'strong' : 'em';
        return { kind, from: index + size, to: close, end: close + size };
      }
      at += length;
    }
    exhausted.set(key, limit);
    return null;
  }

  private link(index: number, end: number, depth: number): { node: Inline; end: number } | null {
    const close = this.brackets.get(index);
    if (close === undefined || close >= end || this.masked[close + 1] !== '(') return null;
    DESTINATION.lastIndex = close + 1;
    const match = DESTINATION.exec(this.text);
    const after = close + 1 + (match?.[0].length ?? 0);
    if (!match || after > end) return null;
    const destination = (match[1] ?? '').replace(/^<|>$/g, '').replace(/\\([!-/:-@[-`{-~])/g, '$1');
    const children = this.read(index + 1, close, depth + 1);
    return { node: { kind: 'link', destination, children }, end: after };
  }
}

/** `isCell`: the text is a table cell's, where `<br>` starts a new line. */
export function parseInline(text: string, isCell = false): Inline[] {
  return new InlineReader(text, findAtoms(text, isCell)).read(0, text.length, 0);
}
