import { describe, expect, it } from 'vitest';
import { commonFolder, looksLikePath, parseSearchResults } from './searchText';

describe('parseSearchResults', () => {
  it('reads matching lines as files with their lines, and the lines around them', () => {
    const text = [
      '/w/src/auth.rs:12:fn refresh_token() {',
      '/w/src/auth.rs-13-    let now = 1;',
      '/w/src/auth.rs:40:    refresh_token();',
      '--',
      '/w/src/my-session.rs-7-// before',
      '/w/src/my-session.rs:8:use refresh_token;',
    ].join('\n');
    const results = parseSearchResults(text);
    expect(results?.matchCount).toBe(3);
    expect(results?.files.map((file) => file.path)).toEqual([
      '/w/src/auth.rs',
      '/w/src/my-session.rs',
    ]);
    expect(results?.files[0]?.lines).toEqual([
      { number: 12, text: 'fn refresh_token() {', isContext: false },
      { number: 13, text: '    let now = 1;', isContext: true },
      { number: 40, text: '    refresh_token();', isContext: false },
    ]);
    expect(results?.files[1]?.lines[0]).toEqual({ number: 7, text: '// before', isContext: true });
  });

  it('reads bare paths as files, after the line that counts them', () => {
    const results = parseSearchResults(
      'Found 3 files\n/w/src/a.ts\n/w/src/b.ts\n/w/My Docs/c.md\n',
    );
    expect(results?.files.map((file) => file.path)).toEqual([
      '/w/src/a.ts',
      '/w/src/b.ts',
      '/w/My Docs/c.md',
    ]);
    expect(results?.matchCount).toBe(0);
    expect(parseSearchResults('src/a.ts\r\nREADME.md')?.files).toHaveLength(2);
  });

  it('reads counts per file, and keeps the CLI’s remarks apart', () => {
    const results = parseSearchResults(
      '/w/a.ts:3\n/w/b.ts:1\n(Results are truncated. Consider using a more specific path.)',
    );
    expect(results?.files.map((file) => [file.path, file.count])).toEqual([
      ['/w/a.ts', 3],
      ['/w/b.ts', 1],
    ]);
    expect(results?.matchCount).toBe(4);
    expect(results?.notes).toEqual([
      '(Results are truncated. Consider using a more specific path.)',
    ]);
  });

  it('leaves text of any other shape alone', () => {
    expect(parseSearchResults('No files found')).toBeNull();
    expect(parseSearchResults('3 matches')).toBeNull();
    expect(parseSearchResults('')).toBeNull();
    expect(parseSearchResults('Error: ripgrep failed: bad regex')).toBeNull();
    // A content line without a number is not a path.
    expect(parseSearchResults('/w/a.ts:const x = 1')).toBeNull();
    // One line that fits no shape makes the whole text plain.
    expect(parseSearchResults('/w/a.ts:1:x\nsomething went wrong here')).toBeNull();
    expect(parseSearchResults('Found 2 files\n')).toBeNull();
  });
});

describe('looksLikePath', () => {
  it('takes what these tools print and nothing like a sentence', () => {
    expect(looksLikePath('/w/a b/c.ts')).toBe(true);
    expect(looksLikePath('~/notes.md')).toBe(true);
    expect(looksLikePath('src/a.rs')).toBe(true);
    expect(looksLikePath('Cargo.lock')).toBe(true);
    expect(looksLikePath('hello world')).toBe(false);
    expect(looksLikePath(' /w/a.ts')).toBe(false);
    expect(looksLikePath('/w/a.ts\u0007')).toBe(false);
    expect(looksLikePath('word')).toBe(false);
  });
});

describe('commonFolder', () => {
  it('finds the folder every path shares', () => {
    expect(commonFolder(['/w/src/a.ts', '/w/src/b/c.ts'])).toBe('/w/src/');
    expect(commonFolder(['/w/src/a.ts', '/w/test/b.ts'])).toBe('/w/');
    expect(commonFolder(['/a/x.ts', '/b/y.ts'])).toBe('');
    expect(commonFolder(['/w/src/a.ts'])).toBe('/w/src/');
    expect(commonFolder([])).toBe('');
  });
});
