import { describe, expect, it } from 'vitest';
import type { DeskNotice, DeskNoticeBody } from '@/ipc/types';
import { approval, finished, noticeOf, question, single } from '../testing/notices';
import { isYes, mayAllow, pressesOf } from './presses';

const SIGHT = { isOperated: false, isWhole: true };

const pressesFor = (notice: DeskNotice, sight = SIGHT) => pressesOf(notice, sight).presses;

/** Every kind of decision that has a yes, allowed by the daemon. */
const DECISIONS: DeskNotice[] = [
  approval('approval'),
  noticeOf(
    'plan',
    // biome-ignore lint/suspicious/noThenProperty: the contract's field, never awaited.
    { kind: 'plan', text: '1. Look', then: 'default' },
    { canAllow: true },
  ),
  noticeOf(
    'session',
    { kind: 'subSession', title: 'Export', text: 'Write it' },
    { canAllow: true },
  ),
  noticeOf(
    'merge',
    { kind: 'merge' },
    { canAllow: true, answer: { kind: 'crewMerge', goal: 'g' } },
  ),
  noticeOf(
    'handIn',
    { kind: 'handIn', text: 'just test' },
    { canAllow: true, answer: { kind: 'crewHandIn', task: 't' } },
  ),
];

describe('a yes', () => {
  it.each(DECISIONS)('stands last under $id when everything speaks for it', (notice) => {
    const last = pressesFor(notice).at(-1);
    expect(last !== undefined && isYes(last)).toBe(true);
  });

  const against: [string, Partial<DeskNotice>, Partial<typeof SIGHT>][] = [
    ['the daemon does not allow it here', { canAllow: false }, {}],
    ['the daemon sends it to the app', { openFor: 'fullAccess' }, {}],
    ['there is no way to answer', { answer: undefined }, {}],
    ['someone else is at this computer', {}, { isOperated: true }],
    ['part of it is out of sight', {}, { isWhole: false }],
  ];

  it.each(against)('is not offered when %s', (_, change, sight) => {
    for (const notice of DECISIONS) {
      const presses = pressesFor({ ...notice, ...change }, { ...SIGHT, ...sight });
      expect(presses.some(isYes)).toBe(false);
      expect(presses.length).toBeGreaterThan(0);
    }
  });

  it('is not offered for the start of a longer text', () => {
    const cut = approval('cut', {
      body: { kind: 'approval', tool: 'Bash', text: 'cargo', isCut: true },
    });
    expect(pressesFor(cut)).toEqual(['deny', 'openWhole']);
  });

  it.each([
    ['a zero-width space', 'rm -rf build\u200b/'],
    ['text turned around', 'echo \u202egnp.exe'],
    ['a tag character', 'echo ok\u{e0041}'],
  ])('is not offered over %s, whatever the daemon says', (_, text) => {
    const notice = approval('hidden', { body: { kind: 'approval', tool: 'Bash', text } });
    expect(mayAllow(notice, SIGHT)).toBe(false);
    expect(pressesFor(notice)).toEqual(['deny', 'openWhole']);
  });

  it('counts what Claude says of it as part of it', () => {
    const body: DeskNoticeBody = {
      kind: 'approval',
      tool: 'Bash',
      text: 'cargo test',
      why: 'safe\u202e',
    };
    expect(mayAllow(approval('why', { body }), SIGHT)).toBe(false);
  });
});

describe('the way to the app', () => {
  it.each([
    ['tooLong', 'openWhole'],
    ['hiddenCharacters', 'openWhole'],
    ['writesFiles', 'openWhole'],
    ['fullAccess', 'open'],
    ['appOnly', 'open'],
  ] as const)('stands in the place of a yes: %s', (openFor, way) => {
    expect(pressesFor(approval('a', { canAllow: false, openFor }))).toEqual(['deny', way]);
  });

  it('is all there is without a way to answer', () => {
    const notice = { ...question('q', single), answer: undefined, openFor: 'appOnly' } as const;
    expect(pressesOf(notice, SIGHT)).toEqual({ field: null, presses: ['open'] });
  });

  it.each<DeskNoticeBody>([
    { kind: 'diskMoved', to: '/Volumes/T7/Linux', freed: 0 },
    { kind: 'diskNotMoved' },
    { kind: 'diskNotStarted' },
  ])('is there under a sandbox’s move: $kind', (body) => {
    const notice = noticeOf('move', body, { group: 'finished', answer: undefined });
    expect(pressesOf(notice, SIGHT)).toEqual({ field: null, presses: ['open'] });
  });

  it('leads to the account of an agent that its provider stopped', () => {
    const notice = noticeOf(
      'stopped',
      { kind: 'providerStopped', provider: 'antigravity', problem: 'suspended' },
      { group: 'failed', answer: undefined, openFor: 'appOnly' },
    );
    expect(pressesOf(notice, SIGHT)).toEqual({ field: null, presses: ['open'] });
  });

  it('is there beside a reply', () => {
    expect(pressesOf(finished('f'), SIGHT)).toEqual({ field: 'reply', presses: ['open'] });
  });
});

describe('what only tells', () => {
  it('has nothing to press', () => {
    const quota = noticeOf(
      'quota',
      { kind: 'quotaRestored', window: 'five_hour' },
      { group: 'computer', answer: undefined },
    );
    expect(pressesOf(quota, SIGHT)).toEqual({ field: null, presses: [] });
  });
});
