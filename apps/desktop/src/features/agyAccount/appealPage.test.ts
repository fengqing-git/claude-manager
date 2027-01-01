import { describe, expect, it } from 'vitest';
import { appealPageFor, appealPageIn } from './appealPage';

describe('the page an appeal is made on', () => {
  it.each(['https://google.com/appeal', 'https://antigravity.google.com/appeal?case=1'])(
    'is one of Google’s: %s',
    (page) => {
      expect(appealPageIn(page)).toBe(page);
    },
  );

  it('goes to the browser as addresses are written', () => {
    expect(appealPageIn('HTTPS://Support.Google.com/a')).toBe('https://support.google.com/a');
  });

  it.each([
    'https://help.example.com/a',
    'https://google.com.example.com/a',
    'https://notgoogle.com/a',
    'https://google.com@example.com/a',
    'https://example.com/google.com',
    'https://forms.gle/a',
    'http://google.com/a',
    'javascript:alert(1)//google.com',
    'https://',
    '',
    undefined,
  ])('is no other: %s', (page) => {
    expect(appealPageIn(page)).toBeNull();
  });
});

describe('the page the button for an appeal opens', () => {
  const GOOGLES = 'https://antigravity.google.com/appeal';

  it.each([
    [
      'the one Google named',
      undefined,
      'https://support.google.com/a?case=1',
      'https://support.google.com/a?case=1',
    ],
    ['Google’s own, where none was named', undefined, undefined, GOOGLES],
    [
      'Google’s own, where the one named is somebody else’s',
      undefined,
      'https://help.example.com/a',
      GOOGLES,
    ],
    ['Google’s own, where the one named is not secure', undefined, 'http://google.com/a', GOOGLES],
    ['none, where it was not Google that said so', 'gateway.example.com', undefined, null],
    [
      'none, though one of Google’s was named there',
      'gateway.example.com',
      'https://google.com/a',
      null,
    ],
  ])('is %s', (_, host, named, page) => {
    expect(appealPageFor(host, named)).toBe(page);
  });
});
