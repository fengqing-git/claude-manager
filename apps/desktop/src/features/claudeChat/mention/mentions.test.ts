import { describe, expect, it } from 'vitest';
import {
  hasMention,
  insertAtCaret,
  insertMention,
  isMentionSafe,
  mentionAt,
  mentionOf,
} from './mentions';

describe('mentionAt', () => {
  it('finds the token at every caret position inside it, and none outside', () => {
    const text = 'see @src/au now';
    const found = Array.from({ length: text.length + 1 }, (_, caret) => mentionAt(text, caret));
    expect(found.slice(0, 5)).toEqual([null, null, null, null, null]);
    expect(found[5]).toEqual({ start: 4, end: 11, query: '' });
    expect(found[8]).toEqual({ start: 4, end: 11, query: 'src' });
    expect(found[11]).toEqual({ start: 4, end: 11, query: 'src/au' });
    expect(found.slice(12)).toEqual([null, null, null, null]);
  });

  it('starts at the beginning of the text or after any whitespace', () => {
    expect(mentionAt('@', 1)).toEqual({ start: 0, end: 1, query: '' });
    expect(mentionAt('line\n@do', 8)).toEqual({ start: 5, end: 8, query: 'do' });
    expect(mentionAt('全形　@檔案', 6)).toEqual({ start: 3, end: 6, query: '檔案' });
  });

  it('is no mention right after CJK text or inside an e-mail address', () => {
    expect(mentionAt('看@src', 5)).toBeNull();
    expect(mentionAt('看 @src', 6)).toEqual({ start: 2, end: 6, query: 'src' });
    expect(mentionAt('mail zoe@example.com', 20)).toBeNull();
  });

  it('is none while a second `@` is typed in the same word', () => {
    expect(mentionAt('@a@b', 4)).toBeNull();
    expect(mentionAt('@a@b', 2)).toEqual({ start: 0, end: 2, query: 'a' });
  });

  it('reaches to the end of the word when the caret is inside it', () => {
    expect(mentionAt('@src/auth.rs and', 4)).toEqual({ start: 0, end: 12, query: 'src' });
  });

  it('is a quoted folder with the caret right after it, and no other quoted path', () => {
    const text = 'see @"My Notes/"';
    expect(mentionAt(text, text.length)).toEqual({ start: 4, end: 16, query: 'My Notes/' });
    expect(mentionAt('@"报告/"看', 6)).toEqual({ start: 0, end: 6, query: '报告/' });
    // Words after it, the caret inside it, or a quoted file: nothing is being typed.
    expect(mentionAt('@"报告/"看', 7)).toBeNull();
    expect(mentionAt('@"报告/"', 5)).toBeNull();
    expect(mentionAt('@"a b.txt"', 10)).toBeNull();
  });

  it('is none for a caret out of range', () => {
    expect(mentionAt('@a', -1)).toBeNull();
    expect(mentionAt('@a', 3)).toBeNull();
    expect(mentionAt('@a', 1.5)).toBeNull();
  });
});

describe('insertMention', () => {
  it('puts a file in place of the token with one space after it', () => {
    const token = mentionAt('look at @sr please', 11);
    expect(token).not.toBeNull();
    if (!token) return;
    expect(
      insertMention('look at @sr please', token, { path: 'src/auth.rs', isDir: false }),
    ).toEqual({ text: 'look at @src/auth.rs please', caret: 21 });
    expect(
      insertMention('@sr', { start: 0, end: 3, query: 'sr' }, { path: 'a.rs', isDir: false }),
    ).toEqual({
      text: '@a.rs ',
      caret: 6,
    });
  });

  it('quotes a folder or file the CLI would not read whole, and names as they are', () => {
    const folder = insertMention(
      'x @报',
      { start: 2, end: 4, query: '报' },
      { path: '报告/', isDir: true },
    );
    expect(folder).toEqual({ text: 'x @"报告/"', caret: 8 });
    const token = mentionAt(folder.text, folder.caret);
    expect(token?.query).toBe('报告/');
    if (!token) return;
    // What is then taken from inside it replaces it whole.
    expect(insertMention(folder.text, token, { path: '报告/总结.md', isDir: false }).text).toBe(
      'x @报告/总结.md ',
    );
    expect(insertMention(folder.text, token, { path: '报告/my plan.md', isDir: false }).text).toBe(
      'x @"报告/my plan.md" ',
    );
    expect(insertMention('@', { start: 0, end: 1, query: '' }, { name: '小明' }).text).toBe(
      '@小明 ',
    );
  });

  it('puts a folder with its slash and no space, the caret still in the token', () => {
    const inserted = insertMention(
      'x @sr',
      { start: 2, end: 5, query: 'sr' },
      { path: 'src/', isDir: true },
    );
    expect(inserted).toEqual({ text: 'x @src/', caret: 7 });
    expect(mentionAt(inserted.text, inserted.caret)?.query).toBe('src/');
  });
});

describe('insertAtCaret', () => {
  it('inserts mentions one space apart with one after the last', () => {
    expect(insertAtCaret('', 0, ['a.rs', 'src/b.rs'])).toEqual({
      text: '@a.rs @src/b.rs ',
      caret: 16,
    });
  });

  it('quotes the paths the CLI would cut short', () => {
    expect(insertAtCaret('看，', 2, ['报告', 'src']).text).toBe('看， @"报告" @src ');
  });

  it('keeps a word before the caret apart from the first mention', () => {
    expect(insertAtCaret('look at the end', 7, ['a.rs'])).toEqual({
      text: 'look at @a.rs the end',
      caret: 14,
    });
    expect(insertAtCaret('look at the end', 8, ['a.rs'])).toEqual({
      text: 'look at @a.rs the end',
      caret: 14,
    });
    expect(insertAtCaret('read', 4, ['a.rs'])).toEqual({ text: 'read @a.rs ', caret: 11 });
  });

  it('changes nothing with no mentions', () => {
    expect(insertAtCaret('keep', 2, [])).toEqual({ text: 'keep', caret: 2 });
  });
});

describe('hasMention and isMentionSafe', () => {
  it('tells a mention from an address or a lone `@`', () => {
    expect(hasMention('read @a.rs')).toBe(true);
    expect(hasMention('@a')).toBe(true);
    expect(hasMention('mail me@example.com')).toBe(false);
    expect(hasMention('at @ noon')).toBe(false);
  });

  it('refuses quotes, `#`, control and direction characters, not spaces', () => {
    expect(isMentionSafe('src/auth.rs')).toBe(true);
    expect(isMentionSafe('文件/說明.md')).toBe(true);
    expect(isMentionSafe('My Notes/todo list.md')).toBe(true);
    for (const path of ['C#/a.cs', 'a\tb', 'say"hi"', 'a\u0007', 'evil‮txt', '']) {
      expect(isMentionSafe(path), JSON.stringify(path)).toBe(false);
    }
  });
});

describe('mentionOf', () => {
  it('leaves bare what the CLI reads whole, and quotes the rest', () => {
    for (const path of ['src/auth.rs', 'src/', 'a_1', '报告/总结.md', '/mnt/cm-host/app']) {
      expect(mentionOf(path)).toBe(`@${path}`);
    }
    for (const path of ['报告', 'docs/报告/', 'My Notes', 'a(1)', 'v2.', 'résumé']) {
      expect(mentionOf(path)).toBe(`@"${path}"`);
    }
  });
});
