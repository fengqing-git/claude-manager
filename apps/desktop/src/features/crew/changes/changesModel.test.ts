import { beforeAll, describe, expect, it } from 'vitest';
import type { DiffRow } from '@/features/claudeChat/tools/diffModel';
import { i18n } from '@/i18n';
import type { CrewDiffFile } from '@/ipc/types';
import {
  type LineComment,
  lineKey,
  lineRef,
  orderedComments,
  sendBackMessage,
  splitPath,
} from './changesModel';

const row = (patch: Partial<DiffRow>): DiffRow => ({
  kind: 'same',
  oldNumber: 4,
  newNumber: 6,
  text: 'let token = Token::new();',
  ...patch,
});

const file = (path: string): CrewDiffFile => ({ path, status: 'modified' });

const comment = (path: string, line: number, patch: Partial<LineComment> = {}): LineComment => ({
  path,
  side: 'new',
  line,
  quote: `line ${line}`,
  text: `fix ${line}`,
  ...patch,
});

describe('the lines a comment sits on', () => {
  it('names a path by its folder and its name', () => {
    expect(splitPath('src/auth/limit.rs')).toEqual({ folder: 'src/auth/', name: 'limit.rs' });
    expect(splitPath('README.md')).toEqual({ folder: '', name: 'README.md' });
  });

  it('goes by the new number, and by the old one for a removed line', () => {
    expect(lineRef('a.rs', row({}))).toEqual({ path: 'a.rs', side: 'new', line: 6 });
    expect(lineRef('a.rs', row({ kind: 'del', newNumber: null }))).toEqual({
      path: 'a.rs',
      side: 'old',
      line: 4,
    });
    expect(lineRef('a.rs', row({ kind: 'note', oldNumber: null, newNumber: null }))).toBeNull();
    expect(lineKey({ path: 'a.rs', side: 'new', line: 6 })).not.toBe(
      lineKey({ path: 'a.rs', side: 'old', line: 6 }),
    );
  });
});

describe('the message comments go back as', () => {
  beforeAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('keeps the files’ own order, then the lines’', () => {
    const comments = [comment('b.rs', 9), comment('gone.rs', 1), comment('a.rs', 30)];
    const keyed = Object.fromEntries([...comments, comment('a.rs', 2)].map((c) => [lineKey(c), c]));
    expect(
      orderedComments(keyed, [file('a.rs'), file('b.rs')]).map((c) => `${c.path}:${c.line}`),
    ).toEqual(['a.rs:2', 'a.rs:30', 'b.rs:9', 'gone.rs:1']);
  });

  it('numbers each with where it is and the line it quotes, then the word on the whole', () => {
    const message = sendBackMessage(
      i18n.t,
      [
        comment('src/auth/limit.rs', 6, { quote: '\tpub const MAX: u32 = 5;', text: ' 用常數 ' }),
        comment('src/auth/session.rs', 41, { side: 'old', quote: '', text: '別拿掉' }),
      ],
      ' 其他都好 ',
    );
    const parts = message.split('\n\n');
    expect(parts).toHaveLength(4);
    expect(parts[1]).toMatch(
      /^1\. .*src\/auth\/limit\.rs.*6.*\n> pub const MAX: u32 = 5;\n用常數$/,
    );
    expect(parts[2]).toMatch(/^2\. .*src\/auth\/session\.rs.*41.*\n別拿掉$/);
    expect(parts[3]).toContain('其他都好');
  });

  it('carries no control characters, and quotes only the start of a long line', () => {
    const message = sendBackMessage(
      i18n.t,
      [comment('a.rs', 1, { quote: `\u001b[31m${'x'.repeat(400)}`, text: 'a\u0007b' })],
      '',
    );
    expect(message).not.toMatch(/(?![\n\t])\p{Cc}/u);
    expect(message).toContain('…');
    expect(message).not.toContain('x'.repeat(161));
    expect(message).toContain('\nab');
  });
});
