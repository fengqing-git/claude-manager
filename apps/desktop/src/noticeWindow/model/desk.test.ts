import { describe, expect, it } from 'vitest';
import type { DeskNotice, DeskNoticeEnd } from '@/ipc/types';
import type { ShellMessage } from '../shell/shell';
import { approval, finished, multi, noticeOf, question, single } from '../testing/notices';
import { blankDesk, type DeskAction, type DeskState, endOf, isOver, reduceDesk } from './desk';

const look = { language: 'zh-TW', theme: null } as const;

let revision = 0;
const list = (notices: DeskNotice[], left: Record<string, DeskNoticeEnd> = {}): DeskAction => {
  revision += 1;
  const ends = Object.entries(left).map(([id, why]) => ({ id, why }));
  const message: ShellMessage = {
    kind: 'notices',
    notices: { epoch: 'e', revision, notices, more: 0, left: ends },
  };
  return { type: 'heard', message };
};
const say = (message: ShellMessage): DeskAction => ({ type: 'heard', message });

const run = (state: DeskState, ...actions: DeskAction[]) => actions.reduce(reduceDesk, state);

/** On screen and connected, with `notices`. */
const deskOf = (...notices: DeskNotice[]) =>
  run(
    blankDesk(look),
    say({
      kind: 'state',
      look,
      connected: true,
      isOperated: false,
      isShown: true,
      notices: { epoch: 'e', revision: 0, notices, more: 0 },
    }),
  );

const idsOf = (state: DeskState) => state.cards.map(({ id }) => id);
const cardOf = (state: DeskState, id: string) => {
  const card = state.cards.find((each) => each.id === id);
  if (!card) throw new Error(`no card ${id}`);
  return card;
};
const phaseOf = (state: DeskState, id: string) => cardOf(state, id).entry.phase;

const pick = (id: string, label: string): DeskAction => ({ type: 'picked', id, label });
const type = (id: string, text: string): DeskAction => ({ type: 'typed', id, text });
const submit = (id: string, isTyped = false): DeskAction => ({ type: 'submitted', id, isTyped });
const sending = (id: string): DeskAction => ({
  type: 'sending',
  id,
  reply: { kind: 'deny', note: '' },
});

describe('the order of the cards', () => {
  it('is the daemon’s, the one nearest the corner open', () => {
    const state = deskOf(approval('a'), finished('f'));
    expect(idsOf(state)).toEqual(['a', 'f']);
    expect(state.openId).toBe('a');
    const news = run(state, list([approval('b'), approval('a'), finished('f')]));
    expect(idsOf(news)).toEqual(['b', 'a', 'f']);
    expect(news.openId).toBe('b');
  });

  it.each([
    ['the pointer is over them', say({ kind: 'pointer', isInside: true })],
    ['the keyboard is here', say({ kind: 'keyboard', hasIt: true })],
    ['something is typed', type('a', 'because')],
  ])('holds still while %s: news goes on top', (_, action) => {
    const state = run(deskOf(approval('a'), finished('f')), action);
    const news = run(state, list([approval('b'), approval('a'), finished('f')]));
    expect(idsOf(news)).toEqual(['a', 'f', 'b']);
    expect(news.openId).toBe('a');
  });

  it('is put right once nobody is at them', () => {
    const state = run(
      deskOf(finished('f')),
      say({ kind: 'pointer', isInside: true }),
      list([approval('a'), finished('f')]),
      say({ kind: 'pointer', isInside: false }),
    );
    expect(idsOf(state)).toEqual(['a', 'f']);
    expect(state.openId).toBe('a');
  });

  it('keeps the card the person opened open', () => {
    const state = run(deskOf(approval('a'), approval('b')), { type: 'opened', id: 'b' });
    const news = run(state, list([approval('n'), approval('a'), approval('b')]));
    expect(news.openId).toBe('b');
    expect(run(news, list([approval('n'), approval('a')])).openId).toBe('n');
  });
});

describe('an answer', () => {
  it('waits to be sent once an option is picked, and none is picked before', () => {
    const state = deskOf(question('q', single));
    expect(cardOf(state, 'q').entry.pages).toEqual([{ picked: [], typed: '' }]);
    const picked = run(state, pick('q', 'SQLite'));
    expect(phaseOf(picked, 'q')).toEqual({
      kind: 'counting',
      reply: { kind: 'answers', answers: [{ labels: ['SQLite'] }] },
      round: 0,
    });
  });

  it('is taken back to where it was', () => {
    const state = run(deskOf(question('q', single)), pick('q', 'SQLite'), {
      type: 'returned',
      id: 'q',
    });
    expect(cardOf(state, 'q').entry).toEqual({
      page: 0,
      pages: [{ picked: [], typed: '' }],
      phase: { kind: 'open' },
    });
  });

  it('starts its three seconds anew when another option is picked', () => {
    const state = run(deskOf(question('q', single)), pick('q', 'SQLite'), pick('q', 'Postgres'));
    expect(phaseOf(state, 'q')).toMatchObject({
      kind: 'counting',
      reply: { answers: [{ labels: ['Postgres'] }] },
      round: 1,
    });
  });

  it('adds up of several, and goes with what is typed', () => {
    const state = run(
      deskOf(question('q', multi)),
      pick('q', 'CSV'),
      pick('q', 'PDF'),
      pick('q', 'CSV'),
      type('q', ' and ODS '),
    );
    expect(phaseOf(state, 'q').kind).toBe('open');
    expect(phaseOf(run(state, submit('q')), 'q')).toMatchObject({
      reply: { answers: [{ labels: ['PDF'], other: 'and ODS' }] },
    });
  });

  it('is not complete with nothing given', () => {
    const state = run(deskOf(question('q', multi)), submit('q'));
    expect(phaseOf(state, 'q').kind).toBe('open');
  });

  it('of one’s own takes the place of an option', () => {
    const own = run(deskOf(question('q', single)), type('q', 'MySQL'), submit('q', true));
    expect(phaseOf(own, 'q')).toMatchObject({
      reply: { answers: [{ labels: [], other: 'MySQL' }] },
    });
  });

  it('goes through every question before it waits to be sent', () => {
    let state = run(deskOf(question('q', single, multi, single)), pick('q', 'SQLite'));
    expect(cardOf(state, 'q').entry.page).toBe(1);
    state = run(state, pick('q', 'CSV'), submit('q'));
    expect(cardOf(state, 'q').entry.page).toBe(2);
    // Back to the first, whose answer changes; the last one still has none.
    state = run(state, { type: 'turned', id: 'q', by: -1 }, { type: 'turned', id: 'q', by: -1 });
    state = run(state, pick('q', 'Postgres'));
    expect(cardOf(state, 'q').entry.page).toBe(2);
    expect(phaseOf(state, 'q').kind).toBe('open');
    state = run(state, pick('q', 'Postgres'));
    expect(phaseOf(state, 'q')).toMatchObject({
      kind: 'counting',
      reply: {
        answers: [{ labels: ['Postgres'] }, { labels: ['CSV'] }, { labels: ['Postgres'] }],
      },
    });
  });

  it.each([
    ['the window goes', say({ kind: 'screen', isShown: false })],
    ['the daemon is gone', say({ kind: 'connection', connected: false })],
  ])('never goes out unseen: %s', (_, action) => {
    const state = run(deskOf(question('q', single)), pick('q', 'SQLite'), action);
    expect(phaseOf(state, 'q').kind).toBe('open');
  });
});

describe('what is typed', () => {
  it('stays with its card, folded or out of sight', () => {
    const state = run(
      deskOf(approval('a'), approval('b')),
      type('a', 'not on Fridays'),
      { type: 'opened', id: 'b' },
      list([approval('n'), approval('b'), approval('a')]),
      say({ kind: 'screen', isShown: false }),
    );
    expect(cardOf(state, 'a').entry.pages[0]?.typed).toBe('not on Fridays');
  });

  it('stays when the notice is over, which the card says', () => {
    const state = run(
      deskOf(approval('a'), approval('b')),
      type('a', 'not on Fridays'),
      list([approval('b')], { a: 'answered' }),
    );
    expect(endOf(cardOf(state, 'a'))).toBe('answered');
    expect(cardOf(state, 'a').entry.pages[0]?.typed).toBe('not on Fridays');
  });

  it('is not given up for an answer that failed', () => {
    const state = run(deskOf(approval('a')), type('a', 'no'), sending('a'), {
      type: 'refused',
      id: 'a',
      problem: 'offline',
      key: 'k',
    });
    expect(phaseOf(state, 'a')).toMatchObject({ kind: 'failed', key: 'k' });
    expect(cardOf(state, 'a').entry.pages[0]?.typed).toBe('no');
  });
});

describe('a notice that is over', () => {
  it('takes its card along when nothing was given', () => {
    const state = run(deskOf(approval('a'), approval('b')), list([approval('b')], { a: 'over' }));
    expect(idsOf(state)).toEqual(['b']);
  });

  it('says so when something was picked, so it never seems to have gone out', () => {
    const state = run(
      deskOf(question('q', single)),
      pick('q', 'SQLite'),
      list([], { q: 'answered' }),
    );
    expect(phaseOf(state, 'q').kind).toBe('open');
    expect(endOf(cardOf(state, 'q'))).toBe('answered');
  });

  it('is not said to be answered elsewhere while the answer given here is on its way', () => {
    const out = run(deskOf(approval('a')), sending('a'), list([], { a: 'answered' }));
    expect(endOf(cardOf(out, 'a'))).toBeNull();
    const sent = run(out, { type: 'settled', id: 'a', outcome: 'denied' });
    expect(cardOf(sent, 'a')).toMatchObject({
      why: null,
      entry: { phase: { kind: 'sent', outcome: 'denied' } },
    });
    expect(idsOf(run(sent, { type: 'dropped', id: 'a' }))).toEqual([]);
  });

  it('was answered here if the line broke before that was heard', () => {
    const refused = { type: 'refused', id: 'a', problem: 'offline', key: 'k' } as const;
    const late = run(deskOf(approval('a')), sending('a'), refused, list([], { a: 'answered' }));
    expect(idsOf(late)).toEqual([]);
    const early = run(deskOf(approval('a')), sending('a'), list([], { a: 'answered' }), refused);
    expect(idsOf(early)).toEqual([]);
  });

  it('says that somebody was first', () => {
    const state = run(deskOf(approval('a')), sending('a'), { type: 'beaten', id: 'a' });
    expect(endOf(cardOf(state, 'a'))).toBe('answered');
    // The daemon's list may still have it for a moment.
    expect(endOf(cardOf(run(state, list([approval('a')])), 'a'))).toBe('answered');
  });
});

describe('an answer that was taken and could not be carried out', () => {
  const merge = () =>
    noticeOf('m', { kind: 'merge' }, { canAllow: true, answer: { kind: 'crewMerge', goal: 'g' } });
  const merging: DeskAction = { type: 'sending', id: 'm', reply: { kind: 'merge' } };
  const blocked: DeskAction = { type: 'refused', id: 'm', problem: 'conflict', key: null };
  const gone = () => list([], { m: 'over' });
  const read: DeskAction = { type: 'putAway', ids: ['m'] };

  it.each<[string, () => DeskAction[]]>([
    ['before that is heard', () => [gone(), blocked]],
    ['after that is heard', () => [blocked, gone()]],
  ])('says why, and stays, when the notice goes %s', (_, actions) => {
    const news = [list([finished('f')]), list([])];
    const state = run(deskOf(merge()), merging, ...actions(), ...news);
    expect(phaseOf(state, 'm')).toMatchObject({ kind: 'failed', problem: 'conflict' });
    // Nobody else dealt with it, and there is nothing left to press.
    expect(endOf(cardOf(state, 'm'))).toBeNull();
    expect(isOver(cardOf(state, 'm'))).toBe(true);
  });

  it('may be tried again while the notice is still there', () => {
    const state = run(deskOf(merge()), merging, blocked, list([merge()]));
    expect(phaseOf(state, 'm').kind).toBe('failed');
    expect(isOver(cardOf(state, 'm'))).toBe(false);
  });

  it('goes once it was read', () => {
    const state = run(deskOf(merge()), merging, gone(), blocked);
    expect(idsOf(run(state, read))).toEqual([]);
    expect(idsOf(run(state, { type: 'returned', id: 'm' }))).toEqual([]);
  });

  it('makes room for the same request made anew', () => {
    const state = run(deskOf(merge()), merging, gone(), blocked);
    for (const anew of [run(state, list([merge()])), run(state, read, list([merge()]))]) {
      expect(cardOf(anew, 'm')).toMatchObject({ why: null, entry: { phase: { kind: 'open' } } });
    }
  });
});

describe('another question under the same id', () => {
  const asked = question('q', single);
  const next = question('q', { ...single, text: 'Which port?' });
  const blank = [{ picked: [], typed: '' }];

  it.each([
    ['picked', pick('q', 'SQLite')],
    ['typed', type('q', 'MySQL')],
  ])('never gets what was %s for the one before', (_, action) => {
    const [before, now, ...more] = run(deskOf(asked), action, list([next])).cards;
    expect(before).toMatchObject({ id: 'q', notice: asked, why: 'over' });
    expect(before?.entry.phase.kind).toBe('open');
    expect(before?.entry.pages).not.toEqual(blank);
    expect(now).toMatchObject({ notice: next, why: null, entry: { pages: blank } });
    expect(more).toEqual([]);
  });

  it('comes once the one before was answered or put away', () => {
    const answered: DeskAction[] = [
      sending('q'),
      { type: 'settled', id: 'q', outcome: 'answered' },
      { type: 'dropped', id: 'q' },
    ];
    for (const done of [answered, [{ type: 'putAway', ids: ['q'] } as const]]) {
      const state = run(deskOf(asked), ...done, list([next]), list([next]));
      expect(state.cards).toMatchObject([{ notice: next, why: null, entry: { pages: blank } }]);
    }
  });

  it('is not what a notice becomes when only its surroundings change', () => {
    const same = [
      { ...asked, brief: { who: 'Work', what: 'still waits' } },
      noticeOf('q', { kind: 'hidden' }, { answer: undefined }),
    ];
    for (const notice of same) {
      const state = run(deskOf(asked), type('q', 'MySQL'), list([notice]), list([asked]));
      expect(state.cards).toMatchObject([{ id: 'q', why: null }]);
      expect(cardOf(state, 'q').entry.pages[0]?.typed).toBe('MySQL');
    }
    const more = finished('f', { body: { kind: 'chatFinished', text: 'And one more thing.' } });
    const state = run(deskOf(finished('f')), type('f', 'thanks'), list([more]));
    expect(state.cards).toMatchObject([{ id: 'f', notice: more, why: null }]);
  });
});

describe('a card put away', () => {
  const away = (...ids: string[]): DeskAction => ({ type: 'putAway', ids });

  it('stays away while the daemon’s list still has it, and may come again later', () => {
    const state = run(deskOf(approval('a'), approval('b')), away('a'));
    expect(idsOf(state)).toEqual(['b']);
    const same = run(state, list([approval('a'), approval('b')]));
    expect(idsOf(same)).toEqual(['b']);
    const later = run(same, list([approval('b')]), list([approval('a'), approval('b')]));
    expect(idsOf(later)).toEqual(['a', 'b']);
  });

  it('comes back when the daemon did not hear of it', () => {
    const state = run(deskOf(approval('a'), approval('b')), away('a'), {
      type: 'restored',
      ids: ['a'],
    });
    expect(idsOf(state)).toEqual(['a', 'b']);
  });

  it('says where it waits the first time, and leaves the room to the next', () => {
    const state = run(deskOf(approval('a'), approval('b')), {
      type: 'putAway',
      ids: ['a'],
      isTold: true,
    });
    expect(phaseOf(state, 'a').kind).toBe('told');
    expect(state.openId).toBe('b');
    expect(idsOf(run(state, list([]), { type: 'dropped', id: 'a' }))).toEqual([]);
  });

  it('closes the list with the last but one', () => {
    const state = run(deskOf(approval('a'), approval('b')), { type: 'listed', isListing: true });
    expect(state.isListing).toBe(true);
    expect(run(state, away('a')).isListing).toBe(false);
  });
});
