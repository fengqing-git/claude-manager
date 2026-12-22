import { describe, expect, it } from 'vitest';
import type { ChatItem, ChatItemsPage, ErrorCode } from '@/gen/proto';
import { type ChatViewer, pastOf, requestEarlier } from './chatViewer';
import { chatRef, DaemonLog, iso, START_MS } from './fixtures/daemonLog';
import { noticeBody, userBody } from './fixtures/messages';
import { events, feed, ids, opened } from './fixtures/viewerSteps';
import { KEPT_ITEMS, MAX_PAGE_ITEMS } from './limits';

describe('older items', () => {
  function long(count: number) {
    const log = new DaemonLog();
    for (let index = 1; index <= count; index += 1) log.add(`user-${index}`, userBody(`m${index}`));
    return log;
  }
  const page = (items: readonly ChatItem[], earlier?: string) => ({
    items: [...items],
    ...(earlier ? { earlier } : {}),
  });

  it('has none to load when the snapshot held everything', () => {
    const { viewer } = opened(long(3));
    expect(viewer.earlier).toBeNull();
    expect(requestEarlier(viewer).actions).toEqual([]);
  });

  it('loads them a page at a time, once, and joins them in before what it holds', () => {
    const log = long(250);
    const all = log.allItems();
    const { viewer } = opened(log, 200, 'o56');
    const asked = requestEarlier(viewer);
    expect(asked.actions).toEqual([{ kind: 'loadEarlier', cursor: 'o56' }]);
    expect(requestEarlier(asked.viewer).actions).toEqual([]);
    const joined = feed(asked.viewer, {
      kind: 'earlier',
      cursor: 'o56',
      page: page(all.slice(0, 50)),
    });
    expect(joined.viewer.entries).toHaveLength(250);
    expect(ids(joined.viewer).slice(0, 2)).toEqual(['user-1', 'user-2']);
    expect(joined.viewer.earlier).toBeNull();
    expect(joined.viewer.said.title).toBe('m1');
  });

  it('holds everything once a page of exactly the most a page holds came without a cursor', () => {
    const log = long(MAX_PAGE_ITEMS * 2);
    const all = log.allItems();
    const asked = requestEarlier(opened(log, MAX_PAGE_ITEMS, 'o205').viewer).viewer;
    const older = page(all.slice(0, MAX_PAGE_ITEMS));
    const { viewer } = feed(asked, { kind: 'earlier', cursor: 'o205', page: older });
    expect(viewer.entries).toHaveLength(MAX_PAGE_ITEMS * 2);
    expect(viewer.earlier).toBeNull();
    expect(requestEarlier(viewer).actions).toEqual([]);
  });

  it('takes no more of an older page than it can hold, and then cannot reach further back', () => {
    const log = long(KEPT_ITEMS + 50);
    const all = log.allItems();
    const asked = requestEarlier(opened(log, KEPT_ITEMS - 10, 'o65').viewer).viewer;
    const older = page(all.slice(0, 60), 'o5');
    const { viewer } = feed(asked, { kind: 'earlier', cursor: 'o65', page: older });
    expect(viewer.entries).toHaveLength(KEPT_ITEMS);
    expect(ids(viewer)[0]).toBe('user-51');
    expect(viewer).toMatchObject({ earlier: null, isCut: true });
  });

  it('keeps what it holds of items a page brings again, and ignores a page it did not ask for', () => {
    const log = long(10);
    const all = log.allItems();
    const { viewer } = opened(log, 5, 'o10');
    const asked = requestEarlier(viewer).viewer;
    const stale = feed(asked, { kind: 'earlier', cursor: 'o3', page: page(all.slice(0, 2)) });
    expect(stale.viewer).toBe(asked);
    const overlapping = all
      .slice(3, 7)
      .map((item) =>
        item.body.kind === 'user' ? { ...item, body: { ...item.body, text: 'old copy' } } : item,
      );
    const joined = feed(asked, {
      kind: 'earlier',
      cursor: 'o10',
      page: page(overlapping, 'o8'),
    }).viewer;
    expect(ids(joined)).toEqual(all.slice(3).map((item) => item.id));
    const kept = joined.entries.find((entry) => entry.item.id === 'user-6')?.item.body;
    expect(kept).toMatchObject({ kind: 'user', text: 'm6' });
    expect(joined.earlier).toBe('o8');
  });

  it('puts a page of the record before what memory holds, whatever its orders say', () => {
    const log = long(3);
    const { viewer } = opened(log, 200, 'hb.u-b');
    const asked = requestEarlier(viewer).viewer;
    const record = [
      { id: 'u-a', order: 9_000_000, at: iso(START_MS), body: userBody('long ago') },
      { id: 'a-a-0', order: 9_001_024, at: iso(START_MS), body: userBody('answered') },
    ];
    const joined = feed(asked, {
      kind: 'earlier',
      cursor: 'hb.u-b',
      page: page(record, 'hb.u-a'),
    }).viewer;
    expect(ids(joined)).toEqual(['u-a', 'a-a-0', 'user-1', 'user-2', 'user-3']);
    log.add('user-4', userBody('m4'));
    const next = feed(joined, events(log.batch())).viewer;
    expect(ids(next).at(-1)).toBe('user-4');
    expect(ids(next)).toHaveLength(6);
  });

  it('asks for the past at once when the snapshot holds nothing the person said', () => {
    const empty = new DaemonLog();
    const { viewer, actions } = opened(empty, 200, 'hn');
    expect(actions).toEqual([{ kind: 'loadEarlier', cursor: 'hn' }]);
    expect(viewer.loadingEarlier).toBe('hn');
    const record = [{ id: 'u-a', order: 9_000_000, at: iso(START_MS), body: userBody('before') }];
    const joined = feed(viewer, { kind: 'earlier', cursor: 'hn', page: page(record) }).viewer;
    empty.add('user-1', userBody('after'));
    expect(ids(feed(joined, events(empty.batch())).viewer)).toEqual(['u-a', 'user-1']);
  });

  it('can ask again after a page failed', () => {
    const { viewer } = opened(long(10), 5, 'o6');
    const asked = requestEarlier(viewer).viewer;
    const failed = feed(asked, { kind: 'earlierFailed', cursor: 'o6' }).viewer;
    expect(requestEarlier(failed).actions).toEqual([{ kind: 'loadEarlier', cursor: 'o6' }]);
  });

  it('leaves out a change to an item it does not hold yet that `earlier` will bring', () => {
    const log = long(10);
    const { viewer } = opened(log, 5, 'o10');
    log.change('user-2', () => userBody('changed'));
    expect(ids(feed(viewer, events(log.batch())).viewer)).toEqual(ids(viewer));
  });
});

describe('a past that does not come', () => {
  const before = { id: 'u-a', order: 9_000_000, at: iso(START_MS), body: userBody('before') };
  /** Taken up, forked or rebuilt: all that was said is a page of the record away. */
  const takenUp = () => opened(new DaemonLog(), 200, 'hn').viewer;
  const ask = (viewer: ChatViewer) => requestEarlier(viewer).viewer;
  const fail = (viewer: ChatViewer, code: ErrorCode) =>
    feed(viewer, { kind: 'earlierFailed', cursor: 'hn', code }).viewer;
  const bring = (viewer: ChatViewer, page: unknown) =>
    feed(viewer, { kind: 'earlier', cursor: 'hn', page: page as ChatItemsPage });

  it.each<[ErrorCode, string]>([
    ['instance_not_running', 'waiting'],
    ['guest_unreachable', 'waiting'],
    ['not_found', 'unread'],
    ['internal', 'unread'],
    ['busy', 'unread'],
    ['disconnected', 'unread'],
    ['invalid_request', 'unread'],
  ])('after %s is %s, and can be asked for again', (code, problem) => {
    const viewer = fail(takenUp(), code);
    expect(viewer).toMatchObject({ earlier: 'hn', loadingEarlier: null, pastProblem: problem });
    expect(requestEarlier(viewer).actions).toEqual([{ kind: 'loadEarlier', cursor: 'hn' }]);
  });

  it('is told of only from a second failure in a row: a fork has no record at first', () => {
    const once = fail(takenUp(), 'not_found');
    expect([takenUp(), once, ask(once)].map(pastOf)).toEqual(['loading', 'loading', 'loading']);
    const twice = fail(ask(once), 'not_found');
    expect([twice, ask(twice)].map(pastOf)).toEqual(['unread', 'unread']);
    // What will not pass by itself in a moment is said at once.
    expect(pastOf(fail(takenUp(), 'instance_not_running'))).toBe('waiting');
    expect(pastOf(bring(takenUp(), { items: [] }).viewer)).toBe('nothing');
  });

  it('is there to ask for again when its page came with nothing in it', () => {
    const { viewer, actions } = bring(takenUp(), { items: [] });
    expect(actions).toEqual([]);
    expect(viewer).toMatchObject({ earlier: 'hn', loadingEarlier: null, pastProblem: 'nothing' });
    expect(requestEarlier(viewer).actions).toEqual([{ kind: 'loadEarlier', cursor: 'hn' }]);
  });

  it('is looked for further back at once when a page says only what became of it', () => {
    const notice = { ...before, id: 'n-b', body: noticeBody('compacted') };
    const { viewer, actions } = bring(takenUp(), { items: [notice], earlier: 'hb.n-b' });
    expect(actions).toEqual([{ kind: 'loadEarlier', cursor: 'hb.n-b' }]);
    expect(pastOf(viewer)).toBe('loading');
  });

  it('is not waited for forever when the answer cannot be read', () => {
    expect(bring(takenUp(), null).viewer).toMatchObject({
      loadingEarlier: null,
      pastProblem: 'unread',
    });
  });

  it('is no longer missing once some of it comes', () => {
    const away = ask(fail(ask(fail(takenUp(), 'internal')), 'internal'));
    expect(pastOf(away)).toBe('unread');
    const { viewer } = bring(away, { items: [before] });
    expect(viewer).toMatchObject({ earlier: null, pastProblem: null, pastMisses: 0 });
    expect(pastOf(viewer)).toBeNull();
    expect(ids(viewer)).toEqual(['u-a']);
  });

  it('is asked for again with a fresh snapshot, and what was said of it stands until then', () => {
    const away = fail(takenUp(), 'instance_not_running');
    const fresh = (log: DaemonLog, earlier?: string) =>
      feed(away, { kind: 'opened', opened: log.opened(200, earlier) });
    const again = fresh(new DaemonLog(chatRef(), 'epoch2'), 'hn');
    expect(again.actions).toEqual([{ kind: 'loadEarlier', cursor: 'hn' }]);
    expect(pastOf(again.viewer)).toBe('waiting');
    // One without a past, or that holds what was said, has nothing to tell.
    expect(pastOf(fresh(new DaemonLog(chatRef(), 'epoch2')).viewer)).toBeNull();
    const spoken = new DaemonLog(chatRef(), 'epoch2');
    spoken.add('user-1', userBody('hello'));
    expect(pastOf(fresh(spoken, 'hb.u-b').viewer)).toBeNull();
  });

  it('above messages already held is told at once, and only asked for by the person', () => {
    const log = new DaemonLog();
    log.add('user-1', userBody('hello'));
    const failed = fail(ask(opened(log, 200, 'hn').viewer), 'internal');
    expect(failed.pastProblem).toBeNull();
    expect([failed, ask(failed)].map(pastOf)).toEqual(['unread', 'unread']);
    expect(pastOf(bring(ask(failed), { items: [before] }).viewer)).toBeNull();
  });
});

describe('its bounds', () => {
  it('keeps the newest items, and a waiting card however old, and can no longer reach older ones', () => {
    const log = new DaemonLog();
    log.add('request-1', {
      kind: 'card',
      ask: { kind: 'permission', tool: 'Bash', subject: 'ls', options: [] },
      state: { state: 'pending' },
    });
    const { viewer } = opened(log, 200, 'o2');
    for (let index = 1; index <= KEPT_ITEMS + 5; index += 1)
      log.add(`user-${index}`, userBody('m'));
    const { viewer: full } = feed(viewer, events(log.batch()));
    expect(full.entries).toHaveLength(KEPT_ITEMS);
    expect(ids(full)[0]).toBe('request-1');
    expect(ids(full).at(-1)).toBe(`user-${KEPT_ITEMS + 5}`);
    expect(full.earlier).toBeNull();
  });

  it('remembers there were older ones it had no room for, until a fresh snapshot', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    log.add('user-0', userBody('m'));
    const few = feed(start, events(log.batch())).viewer;
    expect(few).toMatchObject({ earlier: null, isCut: false });
    for (let index = 1; index <= KEPT_ITEMS; index += 1) log.add(`user-${index}`, userBody('m'));
    const full = feed(few, events(log.batch())).viewer;
    expect(full).toMatchObject({ earlier: null, isCut: true });
    const fresh = feed(full, { kind: 'opened', opened: log.opened(200, 'o9') }).viewer;
    expect(fresh).toMatchObject({ earlier: 'o9', isCut: false });
  });

  it('marks a turn’s end unseen until the person looked, or the next turn started', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    log.add('summary-1', { kind: 'turnEnd', reason: 'done', files: [] });
    const ended = feed(start, events(log.batch())).viewer;
    expect(ended.hasUnseenEnd).toBe(true);
    expect(feed(ended, { kind: 'seen' }).viewer.hasUnseenEnd).toBe(false);
    log.setStatus({ state: 'replying', turnStartedAt: iso(START_MS + 10) });
    expect(feed(ended, events(log.batch())).viewer.hasUnseenEnd).toBe(false);
  });

  it('remembers the mode before plan mode, as the controls changed', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    log.setControls({ mode: 'auto' });
    log.setControls({ mode: 'plan' });
    log.setControls({ mode: 'plan', effort: 'max' });
    expect(feed(start, events(log.batch())).viewer.modeBeforePlan).toBe('auto');
  });
});
