import { describe, expect, it } from 'vitest';
import { checkLink, shownLink } from './profileLinks';

describe('checkLink', () => {
  it('keeps https on a domain name as the store writes it', () => {
    expect(checkLink(' https://Mori-Lab.example.com ')).toEqual({
      kind: 'keep',
      link: 'https://mori-lab.example.com/',
    });
    expect(checkLink('mori-lab.example.com/help?topic=quota')).toEqual({
      kind: 'keep',
      link: 'https://mori-lab.example.com/help?topic=quota',
    });
    expect(checkLink('mori-lab.example.com:8443/privacy')).toEqual({
      kind: 'keep',
      link: 'https://mori-lab.example.com:8443/privacy',
    });
  });

  it('takes the link off when nothing is left', () => {
    expect(checkLink('   ')).toEqual({ kind: 'remove' });
  });

  it('refuses what the daemon would refuse, saying why', () => {
    const cases: [string, string][] = [
      ['http://mori-lab.example.com/', 'notHttps'],
      ['ftp://mori-lab.example.com/', 'notHttps'],
      ['javascript:alert(1)', 'notHttps'],
      ['https://127.0.0.1/', 'notDomain'],
      ['https://2130706433/', 'notDomain'],
      ['https://[::1]/', 'notDomain'],
      ['localhost:3000', 'notDomain'],
      ['https://dev.localhost/', 'notDomain'],
      ['https://intranet/', 'notDomain'],
      ['https://example.com./', 'notDomain'],
      ['https://me@example.com/', 'credentials'],
      ['https://me:secret@example.com/', 'credentials'],
      ['https://example.com/a b', 'invalid'],
      ['https://example.com/\u200b', 'invalid'],
      ['https://example.com/\u202e', 'invalid'],
      [`https://example.com/${'a'.repeat(500)}`, 'tooLong'],
      [`https://example.com/${'é'.repeat(200)}`, 'tooLong'],
    ];
    for (const [given, problem] of cases) {
      expect(checkLink(given), given).toEqual({ kind: 'refuse', problem });
    }
  });
});

describe('shownLink', () => {
  it('drops the scheme and a bare site’s slash', () => {
    expect(shownLink('https://mori-lab.example.com/')).toBe('mori-lab.example.com');
    expect(shownLink('https://mori-lab.example.com/help/')).toBe('mori-lab.example.com/help/');
  });
});
