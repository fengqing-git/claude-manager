import { describe, expect, it } from 'vitest';
import { parseToolDetail, webUrl } from './toolDetail';

const BASH = {
  kind: 'bash',
  stdout: '\u001b[32mok\u001b[0m\n',
  stderr: 'warning',
  interrupted: false,
  note: '',
  cut: 0,
};
const PATCH = {
  kind: 'patch',
  path: '/home/u/app/src/a.rs',
  created: false,
  cut: 0,
  hunks: [
    { oldStart: 40, oldLines: 3, newStart: 40, newLines: 3, lines: [' a', '-b', '+c', ' d'] },
  ],
};
const SOURCES = {
  kind: 'sources',
  query: 'tauri',
  sources: [{ title: 'Tauri', url: 'https://tauri.app/' }],
};
const FETCH = { kind: 'fetch', url: 'https://example.com/a', code: 200, bytes: 18234 };
const IMAGE = { kind: 'image', mediaType: 'image/png', data: 'iVBORw0KGgo=', bytes: 51234 };

describe('parseToolDetail', () => {
  it('reads each kind as the plugin sends it', () => {
    expect(parseToolDetail(BASH)).toEqual({
      kind: 'bash',
      stdout: BASH.stdout,
      stderr: 'warning',
      isInterrupted: false,
      note: '',
      cutChars: 0,
    });
    expect(parseToolDetail(PATCH)).toEqual({
      kind: 'patch',
      path: PATCH.path,
      hunks: PATCH.hunks,
      isNewFile: false,
      cutLines: 0,
    });
    expect(parseToolDetail({ ...PATCH, created: true, hunks: [] })).toMatchObject({
      isNewFile: true,
      hunks: [],
    });
    expect(parseToolDetail(SOURCES)).toEqual(SOURCES);
    expect(parseToolDetail(FETCH)).toEqual(FETCH);
    expect(parseToolDetail({ ...FETCH, code: null, bytes: null })).toMatchObject({
      code: null,
      bytes: null,
    });
    expect(parseToolDetail(IMAGE)).toEqual(IMAGE);
    expect(parseToolDetail({ ...IMAGE, data: null })).toMatchObject({ data: null });
  });

  it('passes on no field it does not know', () => {
    expect(parseToolDetail({ ...FETCH, extra: '<script>' })).toEqual(FETCH);
    expect(
      parseToolDetail({ ...SOURCES, sources: [{ ...SOURCES.sources[0], icon: 'x' }] }),
    ).toEqual(SOURCES);
  });

  it('rejects every shape that is not as agreed', () => {
    const bad: unknown[] = [
      null,
      'bash',
      [],
      { kind: 'other' },
      { ...BASH, stdout: 'x'.repeat(65_537) },
      { ...BASH, stderr: 'x'.repeat(16_385) },
      { ...BASH, note: 'x'.repeat(301) },
      { ...BASH, interrupted: 'no' },
      { ...BASH, cut: -1 },
      { ...BASH, cut: 1.5 },
      { ...BASH, stdout: 7 },
      { ...PATCH, path: '' },
      { ...PATCH, path: 'x'.repeat(4097) },
      { ...PATCH, created: 'yes' },
      { ...PATCH, hunks: 'none' },
      { ...PATCH, hunks: Array.from({ length: 41 }, () => PATCH.hunks[0]) },
      { ...PATCH, hunks: [{ ...PATCH.hunks[0], oldStart: -1 }] },
      { ...PATCH, hunks: [{ ...PATCH.hunks[0], newLines: Number.NaN }] },
      { ...PATCH, hunks: [{ ...PATCH.hunks[0], lines: [' a', 3] }] },
      { ...PATCH, hunks: [{ ...PATCH.hunks[0], lines: ['x'.repeat(1001)] }] },
      { ...PATCH, hunks: [{ ...PATCH.hunks[0], lines: Array(2001).fill(' a') }] },
      {
        ...PATCH,
        hunks: Array.from({ length: 21 }, () => ({
          ...PATCH.hunks[0],
          lines: Array(10).fill('x'.repeat(1000)),
        })),
      },
      { ...SOURCES, sources: Array(21).fill(SOURCES.sources[0]) },
      { ...SOURCES, sources: [{ title: 'x'.repeat(301), url: 'https://a.b/' }] },
      { ...SOURCES, sources: [{ title: 'x', url: 'javascript:alert(1)' }] },
      { ...SOURCES, sources: [{ title: 'x', url: 'file:///etc/passwd' }] },
      { ...SOURCES, sources: [{ title: 'x', url: `https://${'a'.repeat(2048)}` }] },
      { ...SOURCES, sources: ['https://a.b/'] },
      { ...SOURCES, query: 'x'.repeat(2001) },
      { ...FETCH, url: 'ftp://a.b/' },
      { ...FETCH, url: 'https://a.b/\u0000' },
      { ...FETCH, code: '200' },
      { ...FETCH, bytes: -3 },
      { ...IMAGE, mediaType: 'image/svg+xml' },
      { ...IMAGE, data: 'not base64!' },
      { ...IMAGE, data: '' },
      { ...IMAGE, data: 'A'.repeat(524_292) },
      { ...IMAGE, bytes: '5' },
    ];
    for (const raw of bad)
      expect(parseToolDetail(raw), JSON.stringify(raw)?.slice(0, 120)).toBeNull();
  });

  it('takes the largest shapes the plugin may send', () => {
    expect(parseToolDetail({ ...BASH, stdout: 'x'.repeat(65_536), cut: 1000 })).toMatchObject({
      cutChars: 1000,
    });
    expect(parseToolDetail({ ...SOURCES, query: 'q'.repeat(300) })).not.toBeNull();
    expect(parseToolDetail({ ...IMAGE, data: 'A'.repeat(524_288) })).not.toBeNull();
  });
});

describe('webUrl', () => {
  it('offers only http and https addresses', () => {
    expect(webUrl('https://a.b/c?d=1')).toBe('https://a.b/c?d=1');
    expect(webUrl('http://a.b/')).toBe('http://a.b/');
    for (const url of ['javascript:x', 'data:text/html,x', 'https://a b', 'https://', 7, null]) {
      expect(webUrl(url)).toBeNull();
    }
  });
});
