import { beforeEach, describe, expect, it } from 'vitest';
import type { DeskNotice, DeskNoticeBody } from '@/ipc/types';
import { finished, noticeOf } from '../testing/notices';
import { nameOf, namePartsOf, spokenNameOf } from './who';
import { words } from './words';

const DESKTOP = 'Work (Claude Desktop)';

const nearlyFull = (name: string): DeskNoticeBody => ({
  kind: 'quotaNearlyFull',
  name,
  window: 'seven_day',
  percent: 95,
  holds: true,
});
const told = (body: DeskNoticeBody, more: Partial<DeskNotice> = {}) =>
  noticeOf('n', body, { group: 'computer', answer: undefined, ...more });

beforeEach(() => words.changeLanguage('zh-TW'));

describe('whose card it is', () => {
  it('is the sign-in’s when its limit is nearly used up: an account can have two', () => {
    const notice = told(nearlyFull(DESKTOP));
    expect(nameOf(notice)).toBe(DESKTOP);
    expect(spokenNameOf(notice, words.t)).toBe(DESKTOP);
  });

  it('is the account’s when that names none, and on any other kind', () => {
    const until = '2026-12-22T14:00:00Z';
    const others = [
      told(nearlyFull('')),
      told({ kind: 'quotaReached', window: 'five_hour', until }),
      finished('f'),
    ];
    for (const notice of others) expect(nameOf(notice)).toBe('Work');
  });

  it('is the pilot’s where the pilot’s own limit is', () => {
    const member = { name: 'Pilot', isLead: true };
    const notice = told(nearlyFull(DESKTOP));
    const { account } = notice.source;
    expect(nameOf({ ...notice, source: { account, member } })).toBe('Pilot');
    const nameless = { ...member, name: '' };
    expect(nameOf({ ...notice, source: { account, member: nameless } })).toBe(DESKTOP);
  });

  it('is still the sign-in’s with the content hidden', () => {
    const brief = { who: DESKTOP, what: 'x' };
    const hidden = told({ kind: 'hidden' }, { brief });
    expect(nameOf(hidden)).toBe(DESKTOP);
    expect(nameOf({ ...hidden, group: 'finished' })).toBe('Work');
  });

  it('is cut before which sign-in it is, never there: that tells two cards apart', () => {
    const which = '(Claude Desktop)';
    const long = `${'W'.repeat(40)} ${which}`;
    const hidden = told({ kind: 'hidden' });
    for (const notice of [
      told(nearlyFull(long)),
      { ...hidden, brief: { ...hidden.brief, who: long } },
    ]) {
      expect(namePartsOf(notice)).toEqual({ own: `${'W'.repeat(22)}…`, which });
      expect(nameOf(notice)).toHaveLength(40);
    }
    expect(namePartsOf(told(nearlyFull(DESKTOP)))).toEqual({ own: 'Work', which });
  });

  it('is in one part when it does not say which sign-in', () => {
    const { source } = finished('f');
    const home = { ...source, account: { id: 'a', name: 'Work (home)', color: 'blue' } } as const;
    expect(namePartsOf({ ...finished('f'), source: home })).toEqual({
      own: 'Work (home)',
      which: '',
    });
    for (const name of ['Work', '(Work)', `Work (${'W'.repeat(30)})`]) {
      expect(namePartsOf(told(nearlyFull(name)))).toEqual({ own: name, which: '' });
    }
  });

  it('is cut and cleaned, whoever is named', () => {
    expect(nameOf(told(nearlyFull('Wo\u202erk\n(Claude Desktop)')))).toBe(DESKTOP);
    expect(nameOf(told(nearlyFull('W'.repeat(60))))).toHaveLength(40);
  });
});
