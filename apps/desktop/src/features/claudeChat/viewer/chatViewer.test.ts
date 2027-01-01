import { describe, expect, it } from 'vitest';
import type { ChatEvent, ItemBody } from '@/gen/proto';
import { createViewer, openRequest, type ViewerInput, watchInput } from './chatViewer';
import { chatRef, DaemonLog, iso, NEXT_SESSION, START_MS } from './fixtures/daemonLog';
import { assistantBody, toolBody, userBody } from './fixtures/messages';
import { events, feed, ids, opened, textOf } from './fixtures/viewerSteps';
import { MAX_ASSISTANT_ITEM_BYTES } from './limits';

function streaming() {
  const log = new DaemonLog();
  const start = opened(log).viewer;
  log.add('text-t-0', assistantBody('Hel'));
  log.append('text-t-0', 'lo');
  return { log, start, batch: log.batch() };
}

describe('a viewer of the numbered events', () => {
  it('asks for a snapshot first, then for what follows the last event it holds', () => {
    const log = new DaemonLog();
    expect(openRequest(createViewer(log.chat))).toEqual({ epoch: null, after: null });
    const { viewer } = opened(log);
    expect(openRequest(viewer)).toEqual({ epoch: 'epoch1', after: log.next - 1 });
  });

  it('applies the events after a snapshot, streamed pieces included', () => {
    const { start, batch } = streaming();
    const { viewer, actions } = feed(start, events(batch));
    expect(textOf(viewer, 'text-t-0')).toBe('Hello');
    expect(viewer.next).toBe(batch.next);
    expect(actions).toEqual([]);
  });

  it('applies a batch it already has once', () => {
    const { start, batch } = streaming();
    const { viewer } = feed(start, events(batch), events(batch));
    expect(textOf(viewer, 'text-t-0')).toBe('Hello');
  });

  it('takes a streamed piece only past the event its item is as of', () => {
    const log = new DaemonLog();
    log.add('text-t-0', assistantBody('Hello'));
    const start = opened(log).viewer;
    // A piece numbered before the snapshot is already in the snapshot's text.
    const stale: ChatEvent = {
      seq: start.next,
      at: iso(START_MS),
      body: { kind: 'textAppended', id: 'text-t-0', text: 'lo' },
    };
    const later = {
      ...start,
      entries: start.entries.map((entry) => ({ ...entry, asOf: start.next + 5 })),
    };
    const { viewer } = feed(
      later,
      events({ chat: log.chat, epoch: log.epoch, events: [stale], next: start.next + 1 }),
    );
    expect(textOf(viewer, 'text-t-0')).toBe('Hello');
    expect(viewer.next).toBe(start.next + 1);
  });

  it('asks to open again after the last event it holds when one is missing, and applies none past it', () => {
    const { start, batch } = streaming();
    const [first, ...rest] = batch.events;
    const skipped = { ...batch, events: rest };
    const { viewer, actions } = feed(start, events(skipped));
    expect(first).toBeDefined();
    expect(ids(viewer)).toEqual([]);
    expect(actions).toEqual([{ kind: 'reopen', epoch: 'epoch1', after: start.next - 1 }]);
    // Asked once: the next gap waits for the answer.
    expect(feed(viewer, events(skipped)).actions).toEqual([]);
  });

  it('stops at the first gap when the events come out of order', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    log.add('user-1', userBody('one'));
    log.add('user-2', userBody('two'));
    log.add('user-3', userBody('three'));
    const batch = log.batch();
    const [one, two, three] = batch.events as [ChatEvent, ChatEvent, ChatEvent];
    const { viewer, actions } = feed(start, events({ ...batch, events: [one, three, two] }));
    expect(ids(viewer)).toEqual(['user-1']);
    expect(actions).toEqual([{ kind: 'reopen', epoch: 'epoch1', after: one.seq }]);
  });

  it('fetches a batch too large to send, which comes as its `next` alone', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    log.add('user-1', userBody('one'));
    const batch = log.batch();
    const { actions } = feed(start, events({ ...batch, events: [] }));
    expect(actions).toEqual([{ kind: 'reopen', epoch: 'epoch1', after: start.next - 1 }]);
  });

  it('opens again after the events it holds when the stream fell behind', () => {
    const { start } = streaming();
    const { viewer, actions } = feed(start, { kind: 'lagged', next: 99 });
    expect(actions).toEqual([{ kind: 'reopen', epoch: 'epoch1', after: start.next - 1 }]);
    expect(viewer.isReopening).toBe(true);
    expect(feed(viewer, { kind: 'lagged', next: 99 }).actions).toEqual([]);
    // Once that open failed, the next gap asks again.
    const again = feed(viewer, { kind: 'reopenFailed' }, { kind: 'lagged', next: 99 });
    expect(again.actions).toEqual(actions);
  });

  it('takes the events an open after `after` gives, and asks for more while there are', () => {
    const { start, batch, log } = streaming();
    const reopened = feed(start, { kind: 'lagged', next: 0 }).viewer;
    const page: ViewerInput = {
      kind: 'opened',
      opened: {
        kind: 'events',
        events: batch.events.slice(0, 1),
        next: batch.events[0]?.seq ?? 0,
        hasLater: true,
      },
    };
    const first = feed(reopened, page);
    expect(ids(first.viewer)).toEqual(['text-t-0']);
    expect(first.actions).toEqual([{ kind: 'reopen', epoch: 'epoch1', after: start.next }]);
    const rest: ViewerInput = {
      kind: 'opened',
      opened: { kind: 'events', events: batch.events.slice(1), next: log.next, hasLater: false },
    };
    const done = feed(first.viewer, rest);
    expect(textOf(done.viewer, 'text-t-0')).toBe('Hello');
    expect(done.actions).toEqual([]);
    expect(done.viewer.isReopening).toBe(false);
  });

  it('steps over events it cannot read, and still moves on', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    log.unknown({ kind: 'reactionAdded', emoji: '🎉' });
    log.unknown({ kind: 'itemAdded', item: { id: 'x' } });
    log.unknown({ kind: 'statusChanged', status: 'busy' });
    log.add('user-1', userBody('after'));
    const batch = log.batch();
    const broken = [...batch.events, { seq: 'nine', body: {} } as unknown as ChatEvent];
    const { viewer, actions } = feed(start, events({ ...batch, events: broken }));
    expect(ids(viewer)).toEqual(['user-1']);
    expect(viewer.next).toBe(batch.next);
    expect(viewer.skipped).toBe(4);
    expect(actions).toEqual([]);
  });

  it('keeps an item of a kind it does not know, with the plain text it came with', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    log.add('poll-1', { kind: 'poll', question: 'Lunch?' } as unknown as ItemBody, 'Poll: Lunch?');
    const { viewer } = feed(start, events(log.batch()));
    expect(viewer.entries[0]?.item).toMatchObject({
      id: 'poll-1',
      fallback: 'Poll: Lunch?',
      body: { kind: 'unknown' },
    });
  });

  it('holds an answer to its bound however much is streamed into it', () => {
    const log = new DaemonLog();
    log.add('text-t-0', assistantBody('x'.repeat(MAX_ASSISTANT_ITEM_BYTES - 2)));
    const start = opened(log).viewer;
    log.append('text-t-0', '你好');
    const { viewer } = feed(start, events(log.batch()));
    expect(new TextEncoder().encode(textOf(viewer, 'text-t-0') ?? '').length).toBeLessThanOrEqual(
      MAX_ASSISTANT_ITEM_BYTES,
    );
    expect(textOf(viewer, 'text-t-0')?.endsWith('x')).toBe(true);
  });

  it('notes when a call came back, and leaves one a turn settled without an end time', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    log.at(START_MS + 100).add('a', toolBody('a', 'Bash', 'command', { command: 'ls' }, 'ls'));
    log.add('b', toolBody('b', 'Bash', 'command', { command: 'sleep 9' }, 'sleep 9'));
    log
      .at(START_MS + 300)
      .change('a', (body) => ({ ...body, state: 'done', output: 'x' }) as ItemBody);
    log.change('b', (body) => ({ ...body, state: 'stopped' }) as ItemBody);
    const { viewer } = feed(start, events(log.batch()));
    expect(viewer.entries.map((entry) => entry.endedAt)).toEqual([START_MS + 300, null]);
  });

  it('says when the conversation ended, and when `/clear` went on as another', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    log.ended('failed');
    expect(feed(start, events(log.batch())).actions).toEqual([{ kind: 'ended', reason: 'failed' }]);
    const other = new DaemonLog();
    const viewer = opened(other).viewer;
    other.cleared(chatRef(NEXT_SESSION));
    const cleared = feed(viewer, events(other.batch()));
    expect(cleared.actions).toEqual([{ kind: 'cleared', next: chatRef(NEXT_SESSION) }]);
    expect(cleared.viewer.end).toEqual({ kind: 'cleared', next: chatRef(NEXT_SESSION) });
  });
});

describe('a viewer across logs', () => {
  it('opens afresh when a batch is of another epoch, and ignores another conversation’s', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    const batch = { chat: log.chat, epoch: 'epoch2', events: [], next: 9 };
    expect(feed(start, events(batch)).actions).toEqual([
      { kind: 'reopen', epoch: null, after: null },
    ]);
    const stray = { chat: chatRef(NEXT_SESSION), epoch: 'epoch2', events: [], next: 99 };
    expect(feed(start, events(stray))).toEqual({ viewer: start, actions: [] });
  });

  it('follows its own log to another name, from the snapshot that comes with it', () => {
    const log = new DaemonLog();
    log.add('user-1', userBody('first'));
    const start = opened(log).viewer;
    log.chat = chatRef(NEXT_SESSION);
    log.add('user-2', userBody('second'));
    const heard = feed(start, events(log.batch()));
    expect(heard.actions).toEqual([
      { kind: 'followed', chat: log.chat },
      { kind: 'reopen', epoch: null, after: null },
    ]);
    // Nothing of it is taken before, and it is asked for once.
    expect(ids(heard.viewer)).toEqual(['user-1']);
    log.add('user-3', userBody('third'));
    expect(feed(heard.viewer, events(log.batch())).actions).toEqual([]);
    const named = feed(heard.viewer, { kind: 'opened', opened: log.opened() }).viewer;
    expect(named).toMatchObject({ chat: log.chat, following: null, isReopening: false });
    expect(ids(named)).toEqual(['user-1', 'user-2', 'user-3']);
  });

  it('asks once for each name, and takes the events where the snapshot still tells the old one', () => {
    const log = new DaemonLog();
    let { viewer } = opened(log);
    const old = log.chat;
    const under = (session: string) => ({ ...log.batch(), chat: chatRef(session) });
    log.add('user-1', userBody('first'));
    const heard = feed(viewer, events(under(NEXT_SESSION)));
    expect(heard.actions).toHaveLength(2);
    ({ viewer } = feed(heard.viewer, { kind: 'opened', opened: log.opened() }));
    expect(viewer).toMatchObject({ chat: old, following: null });
    log.add('user-2', userBody('second'));
    const again = feed(viewer, events(under(NEXT_SESSION)));
    expect(again.actions).toEqual([]);
    expect(ids(again.viewer)).toEqual(['user-1', 'user-2']);
    log.add('user-3', userBody('third'));
    const third = 'dddddddd-2222-4333-8444-555555555555';
    expect(feed(again.viewer, events(under(third))).actions).toHaveLength(2);
  });

  it('asks for a snapshot, not for events, while one it follows has not come', () => {
    const log = new DaemonLog();
    const followed = feed(opened(log).viewer, { kind: 'followed', chat: chatRef(NEXT_SESSION) });
    expect(openRequest(followed.viewer)).toEqual({ epoch: null, after: null });
  });

  it('takes a new epoch’s snapshot in place of what it held', () => {
    const log = new DaemonLog();
    log.add('user-1', userBody('before the restart'));
    const start = opened(log).viewer;
    const restarted = new DaemonLog(log.chat, 'epoch2', 3);
    restarted.add('user-9', userBody('after it'));
    const { viewer } = feed(start, { kind: 'opened', opened: restarted.opened() });
    expect(viewer.epoch).toBe('epoch2');
    expect(viewer.next).toBe(restarted.next);
    expect(ids(viewer)).toEqual(['user-9']);
    // The same conversation keeps the title its first message gave it.
    expect(viewer.said.title).toBe('before the restart');
  });

  it('follows `/clear` to the next conversation’s snapshot, and no other', () => {
    const log = new DaemonLog();
    log.add('user-1', userBody('first'));
    const start = opened(log).viewer;
    const next = new DaemonLog(chatRef(NEXT_SESSION), 'epoch1-1', 3);
    next.add('user-3', userBody('second'));
    const ignored = feed(start, { kind: 'opened', opened: next.opened() });
    expect(ids(ignored.viewer)).toEqual(['user-1']);
    const followed = feed(
      start,
      { kind: 'followed', chat: next.chat },
      { kind: 'opened', opened: next.opened() },
    );
    expect(followed.actions).toEqual([{ kind: 'followed', chat: next.chat }]);
    expect(followed.viewer.chat).toEqual(next.chat);
    expect(ids(followed.viewer)).toEqual(['user-3']);
    expect(followed.viewer.said.title).toBe('second');
    next.add('user-4', userBody('third'));
    expect(ids(feed(followed.viewer, events(next.batch())).viewer)).toEqual(['user-3', 'user-4']);
  });

  it('keeps the desktop’s frame of its own conversation only', () => {
    const log = new DaemonLog();
    const start = opened(log).viewer;
    const frame = { chat: chatRef(NEXT_SESSION) } as never;
    expect(feed(start, { kind: 'desktop', desktop: frame }).viewer.desktop).toBeNull();
  });

  it('reads the desktop stream’s frames', () => {
    const log = new DaemonLog();
    expect(watchInput({ lagged: { next: 4 } })).toEqual({ kind: 'lagged', next: 4 });
    expect(watchInput({ followed: { chat: log.chat } })).toEqual({
      kind: 'followed',
      chat: log.chat,
    });
    expect(watchInput({ error: { code: 'internal' } } as never)).toBeNull();
    expect(watchInput(null as never)).toBeNull();
  });
});
