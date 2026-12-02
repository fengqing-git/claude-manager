import { describe, expect, it } from 'vitest';
import { parseCompanyAnnouncements } from './companyAnnouncements';

const RULES = '公司 AI 使用規範：\n1. 不得把客戶資料貼給 AI。\n2. AI 產出的程式碼要經人工審查。';

describe('parseCompanyAnnouncements', () => {
  it('keeps each announcement as written, line breaks and all', () => {
    expect(parseCompanyAnnouncements({ texts: [RULES], isFromOrganization: true })).toEqual({
      texts: [RULES],
      isFromOrganization: true,
    });
  });

  it('makes the text plain: no control characters, no reversed runs, one kind of line break', () => {
    const parsed = parseCompanyAnnouncements({
      texts: ['  First\r\nSecond\rThird\u0007\u001b[31m red\u202e evil\u2066 x\u2069\tend  '],
    });
    expect(parsed?.texts).toEqual(['First\nSecond\nThird[31m red evil x\tend']);
  });

  it('leaves out what is not text, blank or said twice, and stops at ten', () => {
    const many = Array.from({ length: 14 }, (_, index) => `Notice ${index}`);
    const parsed = parseCompanyAnnouncements({
      texts: ['A', 7, null, '', ' \n ', 'A', { text: 'B' }, ...many],
    });
    // The first ten entries are looked at; four of those are no announcement and one says A again.
    expect(parsed?.texts).toEqual(['A', 'Notice 0', 'Notice 1', 'Notice 2']);
  });

  it('cuts an announcement at ten thousand characters', () => {
    const parsed = parseCompanyAnnouncements({ texts: ['y'.repeat(30_000)] });
    expect(parsed?.texts[0]).toHaveLength(10_000);
  });

  it('never leaves half a character, at the cut or anywhere else', () => {
    const emoji = parseCompanyAnnouncements({ texts: [`x${'\u{1f600}'.repeat(6_000)}`] });
    expect(emoji?.texts[0]).toHaveLength(9_999);
    expect(emoji?.texts[0]?.endsWith('\u{1f600}')).toBe(true);
    const lone = parseCompanyAnnouncements({ texts: ['a\ud83db\ude00c'] });
    expect(lone?.texts).toEqual(['abc']);
  });

  it('removes every mark that turns text around, the invisible ones included', () => {
    const parsed = parseCompanyAnnouncements({
      texts: ['a\u200eb\u200fc\u061cd\u202ae\u2067f\u2069g'],
    });
    expect(parsed?.texts).toEqual(['abcdefg']);
  });

  it('counts as the organization’s only when it says so in so many words', () => {
    expect(parseCompanyAnnouncements({ texts: ['A'], isFromOrganization: 'yes' })).toEqual({
      texts: ['A'],
      isFromOrganization: false,
    });
  });

  it('refuses anything but a list', () => {
    expect(parseCompanyAnnouncements({ texts: 'A' })).toBeNull();
    expect(parseCompanyAnnouncements({})).toBeNull();
  });
});
