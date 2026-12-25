import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { describe, expect, it } from 'vitest';

const ROOT = join(process.cwd(), 'src');
const read = (ending: string) =>
  readdirSync(ROOT, { recursive: true, encoding: 'utf8' })
    .filter((path) => path.endsWith(ending) && !path.endsWith(`.test${ending}`))
    .map((path) => [path, readFileSync(join(ROOT, path), 'utf8')] as const);
const sheets = new Map(read('.css'));

/** Buttons whose words stand on a line as high as its letters. */
const LOW_BUTTON = /import \{[^}]*\b(Button|ChatButton)\b[^}]*\} from '[^']*\/(?:ui|kit|\.)\/\1'/;
const HAS_ROOM = /(?:^|\s)(?:padding(?:-block)?: [1-9]|(?:min-)?height: )/;

/** What a stylesheet declares for a class, whatever the width. */
function declared(css: string, name: string): string {
  return [...css.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/^([^\s@}][^{}]*)\{([^{}]*)\}/gm)]
    .filter(([, selector = '']) => selector.split(',').some((one) => one.trim() === `.${name}`))
    .map(([, , body]) => body)
    .join('');
}

/** The opening tags around a line, nearest first, as the formatter's indentation tells them. */
function tagsAround(lines: readonly string[], at: number): string[] {
  const tags: string[] = [];
  let depth = lines[at]?.search(/\S/) ?? 0;
  // Where the tag above closes, when it is written over several lines.
  let end: number | undefined;
  for (let i = at - 1; i >= 0; i--) {
    const line = lines[i] ?? '';
    const indent = line.search(/\S/);
    if (indent < 0 || indent >= depth) continue;
    const isEnd = line.trim() === '>';
    depth = isEnd ? indent + 1 : indent;
    if (/^\s*<\w/.test(line)) {
      // Its own attributes only, not what is drawn in one of them.
      const own = lines.slice(i, (end ?? i) + 1);
      tags.push(
        own
          .filter((each) => each.search(/\S/) <= indent + 2)
          .join('\n')
          .trim(),
      );
    }
    end = isEnd ? i : undefined;
  }
  return tags;
}

/** A component's classes that end in an ellipsis on a line too low for the tails of g and y. */
function cutLines(code: string, sheetOf: (from: string) => string | undefined): string[] {
  const css = new Map(
    [...code.matchAll(/import (\w+) from '([^']+\.css)'/g)].map(([, name, from = '']) => [
      name,
      sheetOf(from) ?? '',
    ]),
  );
  const button = LOW_BUTTON.exec(code)?.[1];
  const lines = code.split('\n');
  const rulesOf = (text: string) =>
    [...text.matchAll(/(\w+)\.(\w+)/g)].map(([, sheet, name = '']) =>
      declared(css.get(sheet) ?? '', name),
    );
  const lineOf = (text: string) =>
    rulesOf(text)
      .map((rule) => /(?:line-height:|font:[^;]*\/)\s*([^;\s]+)/.exec(rule)?.[1])
      .find(Boolean) ?? (button && new RegExp(`^<${button}\\b`).test(text) ? '1' : undefined);
  return lines.flatMap((line, at) =>
    [...line.matchAll(/(\w+)\.(\w+)/g)].flatMap(([used]) => {
      const rule = rulesOf(used).join('');
      if (!rule.includes('text-overflow: ellipsis') || HAS_ROOM.test(rule)) return [];
      return [used, ...tagsAround(lines, at)].map(lineOf).find(Boolean) === '1' ? [used] : [];
    }),
  );
}

describe('a line that ends in an ellipsis', () => {
  it('has room for the tails of g and y where it is as low as its letters', () => {
    const components = read('.tsx');
    expect(components.length).toBeGreaterThan(300);
    const cut = components.flatMap(([path, code]) =>
      cutLines(code, (from) =>
        sheets.get(from.startsWith('@/') ? from.slice(2) : join(dirname(path), from)),
      ).map((used) => `${path}: ${used}`),
    );
    expect(cut).toEqual([]);
  });

  it('is found by the check, so the check can fail', () => {
    const css = '.pill { font: 12px / 1 a; }\n.name { overflow: hidden; text-overflow: ellipsis; }';
    const inside = (outer: string) =>
      `import styles from './a.css';\n${outer}\n  <b className={styles.name}>`;
    expect(cutLines(inside('<p className={styles.pill}>'), () => css)).toEqual(['styles.name']);
    expect(cutLines(inside('<p>'), () => css)).toEqual([]);
  });
});
