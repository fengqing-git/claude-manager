import { describe, expect, it } from 'vitest';
import { applyBridgeMessage, INITIAL_CHAT } from '../chatModel';
import { parseBridgeLine } from '../protocol';
import { nextAnnouncements, parseCompanyAnnouncements } from './companyAnnouncements';

const RULES = '公司 AI 使用規範：\n1. 不得把客戶資料貼給 AI。\n2. AI 產出的程式碼要經人工審查。';

const line = (event: Record<string, unknown>) => JSON.stringify({ type: 'event', event });
const told = (texts: unknown, isFromOrganization: unknown = true) =>
  parseBridgeLine(line({ kind: 'company_announcements', texts, isFromOrganization }));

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

describe('the company_announcements event', () => {
  it('is read off the bridge as one of the plugin’s events', () => {
    expect(told([RULES])).toEqual({
      type: 'event',
      event: { kind: 'company_announcements', texts: [RULES], isFromOrganization: true },
    });
    expect(told('not a list')).toBeNull();
  });

  it('shows on the tab, changes with the settings, and goes when they hold none', () => {
    const first = told([RULES]);
    if (!first) throw new Error('no event');
    const shown = applyBridgeMessage(INITIAL_CHAT, first);
    expect(shown.companyAnnouncements).toEqual({ texts: [RULES], isFromOrganization: true });

    const again = told([RULES]);
    if (!again) throw new Error('no event');
    expect(applyBridgeMessage(shown, again)).toBe(shown);

    const changed = told(['Welcome'], false);
    if (!changed) throw new Error('no event');
    expect(applyBridgeMessage(shown, changed).companyAnnouncements).toEqual({
      texts: ['Welcome'],
      isFromOrganization: false,
    });

    const none = told([]);
    if (!none) throw new Error('no event');
    expect(applyBridgeMessage(shown, none).companyAnnouncements).toBeNull();
  });

  it('outlasts /clear, as the session it belongs to does', () => {
    const first = told([RULES]);
    if (!first) throw new Error('no event');
    const shown = applyBridgeMessage(INITIAL_CHAT, first);
    const cleared = applyBridgeMessage(shown, {
      type: 'event',
      event: { kind: 'command_output', name: 'clear', args: '', text: '' },
    });
    expect(cleared.items).toEqual([]);
    expect(cleared.companyAnnouncements).toBe(shown.companyAnnouncements);
  });
});

describe('nextAnnouncements', () => {
  it('keeps the very same value when nothing changed, so nothing draws again', () => {
    const current = { texts: ['A', 'B'], isFromOrganization: true };
    expect(nextAnnouncements(current, { texts: ['A', 'B'], isFromOrganization: true })).toBe(
      current,
    );
    expect(nextAnnouncements(current, { texts: ['B', 'A'], isFromOrganization: true })).not.toBe(
      current,
    );
  });
});
