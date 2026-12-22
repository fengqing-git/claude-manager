// The block structure of what models write, read the CommonMark way where it matters to them:
// fences of any length and either kind, items that hold their own blocks (a fence or a list
// inside a numbered step), loose lists that keep counting across blank lines. Lenient where
// models are sloppy: an item's lines need only be indented past its marker.

/** The side a table's column keeps to; null for none said. */
export type Align = 'left' | 'center' | 'right' | null;

export type Block =
  | { kind: 'heading'; level: 1 | 2 | 3; text: string }
  | { kind: 'code'; language: string; text: string }
  | {
      kind: 'list';
      ordered: boolean;
      start: number;
      items: Block[][];
      /** When any item is a task: whether each one is done, null for one that is no task. */
      tasks?: (boolean | null)[];
    }
  | { kind: 'quote'; blocks: Block[] }
  | { kind: 'table'; head: string[]; rows: string[][]; aligns?: Align[] }
  | { kind: 'rule' }
  | { kind: 'paragraph'; text: string };

/** Lists and quotes nested deeper than this keep their content as plain text. */
const MAX_DEPTH = 8;
const TAB_STOP = 4;

const FENCE_OPEN = /^([ \t]*)(`{3,}|~{3,})(.*)$/;
const FENCE_CLOSE = /^([ \t]*)(`{3,}|~{3,})[ \t]*$/;
const HEADING = /^[ \t]{0,3}(#{1,6})(?:[ \t]+|$)/;
const CLOSING_HASHES = /(?:^|[ \t])#+$/;
const RULE = /^[ \t]{0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$/;
const QUOTE = /^[ \t]{0,3}>/;
const QUOTE_MARK = /^[ \t]{0,3}> ?/;
const LIST_ITEM = /^([ \t]*)([-*+]|\d{1,9}[.)])(?:([ \t]+)(.*))?$/;
/** A task's box at the start of an item; one with no words after it yet is still being written. */
const TASK = /^\[([ xX])\](?:[ \t]+|$)/;
/** Matched against a trimmed line, which keeps it linear on long runs of spaces. */
const TABLE_RULE = /^\|?\s*:?-{2,}:?\s*(?:\|\s*:?-{2,}:?\s*)*\|?$/;
const UNESCAPED_PIPE = /(?<!\\)\|/;

interface Fence {
  indent: number;
  marker: string;
  length: number;
  info: string;
}

interface Marker {
  indent: number;
  ordered: boolean;
  start: number;
  /** Where the item's content begins: lines indented this far belong to it. */
  width: number;
  content: string;
}

/** The columns `whitespace` takes, tabs reaching the next stop. */
function columns(whitespace: string): number {
  let column = 0;
  for (const character of whitespace) {
    column = character === '\t' ? column + TAB_STOP - (column % TAB_STOP) : column + 1;
  }
  return column;
}

function indentOf(line: string): number {
  return columns(/^[ \t]*/.exec(line)?.[0] ?? '');
}

/** `line` with up to `count` columns of its indentation taken off. */
function stripColumns(line: string, count: number): string {
  let column = 0;
  let index = 0;
  while (index < line.length && column < count) {
    const character = line[index];
    if (character === ' ') column += 1;
    else if (character === '\t') {
      const next = column + TAB_STOP - (column % TAB_STOP);
      if (next > count) return ' '.repeat(next - count) + line.slice(index + 1);
      column = next;
    } else break;
    index += 1;
  }
  return line.slice(index);
}

function isBlank(line: string | undefined): boolean {
  return line === undefined || line.trim() === '';
}

function openFence(line: string): Fence | null {
  const match = FENCE_OPEN.exec(line);
  const run = match?.[2];
  if (!match || !run) return null;
  const info = match[3] ?? '';
  // A backtick fence's info never holds a backtick: such a line is inline code.
  if (run.startsWith('`') && info.includes('`')) return null;
  return {
    indent: columns(match[1] ?? ''),
    marker: run.charAt(0),
    length: run.length,
    info: info.trim(),
  };
}

function closesFence(line: string, fence: Fence): boolean {
  const match = FENCE_CLOSE.exec(line);
  const run = match?.[2];
  return (
    run !== undefined &&
    run.charAt(0) === fence.marker &&
    run.length >= fence.length &&
    columns(match?.[1] ?? '') <= fence.indent + 3
  );
}

function listMarker(line: string): Marker | null {
  const match = LIST_ITEM.exec(line);
  const marker = match?.[2];
  if (!match || !marker || RULE.test(line)) return null;
  const indent = columns(match[1] ?? '');
  const content = match[4] ?? '';
  const gap = columns(match[3] ?? ' ');
  const ordered = /\d/.test(marker);
  return {
    indent,
    ordered,
    start: ordered ? Number.parseInt(marker, 10) : 1,
    // Content set five or more columns past the marker still starts one column after it.
    width: indent + marker.length + (content === '' || gap > 4 ? 1 : gap),
    content,
  };
}

function isTableStart(line: string, next: string | undefined): boolean {
  const rule = next?.trim() ?? '';
  return line.includes('|') && rule.includes('-') && TABLE_RULE.test(rule);
}

/** Only a list's first item can break into a paragraph, and a number only when it is 1. */
function startsList(marker: Marker | null): boolean {
  return marker !== null && marker.content !== '' && (!marker.ordered || marker.start === 1);
}

function interruptsParagraph(line: string, next: string | undefined): boolean {
  return (
    openFence(line) !== null ||
    HEADING.test(line) ||
    QUOTE.test(line) ||
    RULE.test(line) ||
    startsList(listMarker(line)) ||
    isTableStart(line, next)
  );
}

/** A row's cells; `\|` is a pipe inside a cell, as in a code span showing a shell pipeline. */
function cells(line: string): string[] {
  const row = line.trim().replace(/^\|/, '');
  const inner = /(?<!\\)\|$/.test(row) ? row.slice(0, -1) : row;
  return inner.split(UNESCAPED_PIPE).map((cell) => cell.trim().replace(/\\\|/g, '|'));
}

/** Each column's side, from the colons of the rule under a table's head. */
function alignsOf(rule: string): Align[] {
  return cells(rule).map((cell): Align => {
    if (cell.endsWith(':')) return cell.startsWith(':') ? 'center' : 'right';
    return cell.startsWith(':') ? 'left' : null;
  });
}

function nextFilled(lines: readonly string[], from: number): number {
  for (let index = from; index < lines.length; index += 1) {
    if (!isBlank(lines[index])) return index;
  }
  return -1;
}

/** The blocks of nested content, or its text as it stands once nesting runs too deep. */
function nested(lines: string[], depth: number): Block[] {
  if (depth < MAX_DEPTH) return blocksOf(lines, depth + 1);
  const text = lines.join('\n').trim();
  return text === '' ? [] : [{ kind: 'paragraph', text }];
}

/** Reads the fence opening at `start`; one still streaming runs to the end of the text. */
function readFence(lines: readonly string[], start: number, fence: Fence, blocks: Block[]): number {
  const body: string[] = [];
  let index = start + 1;
  while (index < lines.length && !closesFence(lines[index] ?? '', fence)) {
    body.push(stripColumns(lines[index] ?? '', fence.indent));
    index += 1;
  }
  blocks.push({ kind: 'code', language: fence.info, text: body.join('\n') });
  return index + 1;
}

/** Reads one item's lines after its marker line, returning where the item ends. */
function readItem(lines: readonly string[], start: number, marker: Marker, body: string[]): number {
  // A nested bullet list may sit two columns in, as models often write it under a number; a
  // number needs the item's full indent, or it is the next step.
  const childIndent = Math.min(marker.width, marker.indent + 2);
  const belongs = (line: string, leeway: number) => {
    const child = listMarker(line);
    const indent = indentOf(line);
    return child ? indent >= (child.ordered ? marker.width : childIndent) : indent >= leeway;
  };
  let fence = openFence(marker.content);
  let index = start;
  while (index < lines.length) {
    const line = lines[index] ?? '';
    if (fence) {
      const inner = stripColumns(line, marker.width);
      body.push(inner);
      if (closesFence(inner, fence)) fence = null;
      index += 1;
      continue;
    }
    if (isBlank(line)) {
      const after = nextFilled(lines, index);
      if (after === -1 || !belongs(lines[after] ?? '', childIndent)) return index;
      while (index < after) {
        body.push('');
        index += 1;
      }
      continue;
    }
    const indent = indentOf(line);
    if (!belongs(line, marker.indent + 1)) return index;
    const inner = stripColumns(line, Math.min(indent, marker.width));
    body.push(inner);
    fence = openFence(inner);
    index += 1;
  }
  return index;
}

function readList(
  lines: readonly string[],
  start: number,
  first: Marker,
  depth: number,
  blocks: Block[],
): number {
  const items: Block[][] = [];
  const tasks: (boolean | null)[] = [];
  let index = start;
  while (index < lines.length) {
    const marker = listMarker(lines[index] ?? '');
    if (!marker || marker.ordered !== first.ordered) break;
    const task = TASK.exec(marker.content);
    tasks.push(task ? task[1] !== ' ' : null);
    if (task) marker.content = marker.content.slice(task[0].length);
    const body = [marker.content];
    index = readItem(lines, index + 1, marker, body);
    items.push(nested(body, depth));
    // A blank line between two items keeps the list, and its numbering, going.
    const after = nextFilled(lines, index);
    if (after > index && listMarker(lines[after] ?? '')?.ordered === first.ordered) index = after;
  }
  const hasTasks = tasks.some((task) => task !== null);
  blocks.push({
    kind: 'list',
    ordered: first.ordered,
    start: first.start,
    items,
    ...(hasTasks && { tasks }),
  });
  return index;
}

function blocksOf(lines: readonly string[], depth: number): Block[] {
  const blocks: Block[] = [];
  let index = 0;
  while (index < lines.length) {
    const line = lines[index] ?? '';
    const fence = openFence(line);
    const heading = HEADING.exec(line);
    const marker = listMarker(line);
    if (isBlank(line)) {
      index += 1;
    } else if (fence) {
      index = readFence(lines, index, fence, blocks);
    } else if (heading) {
      const level = Math.min(heading[1]?.length ?? 1, 3) as 1 | 2 | 3;
      const text = line.slice(heading[0].length).trimEnd().replace(CLOSING_HASHES, '').trimEnd();
      blocks.push({ kind: 'heading', level, text });
      index += 1;
    } else if (RULE.test(line)) {
      blocks.push({ kind: 'rule' });
      index += 1;
    } else if (QUOTE.test(line)) {
      const body: string[] = [];
      while (index < lines.length && QUOTE.test(lines[index] ?? '')) {
        body.push((lines[index] ?? '').replace(QUOTE_MARK, ''));
        index += 1;
      }
      blocks.push({ kind: 'quote', blocks: nested(body, depth) });
    } else if (marker) {
      index = readList(lines, index, marker, depth, blocks);
    } else if (isTableStart(line, lines[index + 1])) {
      const head = cells(line);
      const aligns = alignsOf(lines[index + 1] ?? '');
      const isAligned = aligns.some((align) => align !== null);
      const rows: string[][] = [];
      index += 2;
      while (index < lines.length && (lines[index] ?? '').includes('|')) {
        rows.push(cells(lines[index] ?? ''));
        index += 1;
      }
      blocks.push({ kind: 'table', head, rows, ...(isAligned && { aligns }) });
    } else {
      const body = [line];
      index += 1;
      while (
        index < lines.length &&
        !isBlank(lines[index]) &&
        !interruptsParagraph(lines[index] ?? '', lines[index + 1])
      ) {
        body.push(lines[index] ?? '');
        index += 1;
      }
      blocks.push({ kind: 'paragraph', text: body.join('\n') });
    }
  }
  return blocks;
}

export function parseBlocks(source: string): Block[] {
  return blocksOf(source.replace(/\r\n?/g, '\n').split('\n'), 0);
}
