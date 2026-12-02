// Inputs of every kind and shape for the viewer, the daemon's well-formed ones among them.
import type { ChatViewer, ViewerInput } from '../chatViewer';
import { chatRef, NEXT_SESSION } from './daemonLog';
import { DESKTOP } from './desktopFrame';
import { IDS, item, maybe, odd, type Random } from './fuzzItems';

export { random } from './fuzzItems';

const STATUS = {
  state: 'replying',
  isLive: true,
  turnTokens: 4,
  turnStartedAt: '2027-01-15T08:00:00Z',
};

function eventBody(r: Random): unknown {
  switch (r.below(12)) {
    case 0:
    case 1:
      return { kind: 'itemAdded', item: item(r) };
    case 2:
      return { kind: 'itemChanged', item: item(r) };
    case 3:
    case 4:
      return { kind: 'textAppended', id: maybe(r, r.pick(IDS)), text: maybe(r, 'more ') };
    case 5:
      return {
        kind: 'statusChanged',
        status: maybe(r, {
          ...STATUS,
          state: r.pick(['idle', 'replying', 'weird']),
          isLive: maybe(r, true),
        }),
      };
    case 6:
      return {
        kind: 'controlsChanged',
        controls: maybe(r, {
          mode: maybe(r, r.pick(['plan', 'auto', 'odd'])),
          modes: [],
          models: maybe(r, [{ id: 'opus', label: 'Opus' }]),
          efforts: [],
        }),
      };
    case 7:
      return {
        kind: 'queueChanged',
        queue: maybe(r, [
          { id: 'q', key: 'k', text: 't', images: maybe(r, []), isFailed: maybe(r, false) },
        ]),
      };
    case 8:
      return { kind: 'cleared', next: maybe(r, chatRef(NEXT_SESSION)) };
    case 9:
      return { kind: 'ended', reason: maybe(r, 'failed') };
    default:
      return r.next() < 0.5 ? { kind: 'somethingNew', x: 1 } : odd(r);
  }
}

function eventsFrom(r: Random, viewer: ChatViewer): unknown[] {
  const count = r.below(6);
  const events: unknown[] = [];
  let seq = viewer.next + (r.next() < 0.15 ? r.below(3) - 1 : 0);
  for (let index = 0; index < count; index += 1) {
    events.push(
      r.next() < 0.04
        ? odd(r)
        : { seq: maybe(r, seq), at: maybe(r, '2027-01-15T08:00:01Z'), body: eventBody(r) },
    );
    seq += r.next() < 0.9 ? 1 : r.pick([0, 2, -1]);
  }
  if (r.next() < 0.1) events.reverse();
  return events;
}

export function snapshot(r: Random, chat = chatRef()): unknown {
  return {
    kind: 'snapshot',
    chat: maybe(r, chat),
    epoch: maybe(r, r.pick(['epoch1', 'epoch2'])),
    next: maybe(r, 1 + r.below(30)),
    title: 'T',
    cwd: '/w',
    status: maybe(r, STATUS),
    controls: maybe(r, { modes: [], models: [], efforts: [] }),
    queue: maybe(r, []),
    items: maybe(
      r,
      Array.from({ length: r.below(8) }, () => item(r)),
    ),
    earlier: maybe(r, r.next() < 0.5 ? 'o3' : undefined),
  };
}

export function input(r: Random, viewer: ChatViewer): ViewerInput {
  const chat = r.next() < 0.9 ? viewer.chat : chatRef(NEXT_SESSION);
  switch (r.below(12)) {
    case 0:
      return { kind: 'opened', opened: snapshot(r, chat) as never };
    case 1:
      return {
        kind: 'opened',
        opened: maybe(r, {
          kind: 'events',
          events: eventsFrom(r, viewer),
          next: viewer.next + r.below(4),
          hasLater: r.next() < 0.3,
        }) as never,
      };
    case 2:
      return { kind: 'lagged', next: r.below(50) };
    case 3:
      return { kind: 'followed', chat: maybe(r, chatRef(NEXT_SESSION)) as never };
    case 4:
      return {
        kind: 'earlier',
        cursor: maybe(r, viewer.loadingEarlier ?? 'o3') as never,
        page: maybe(r, { items: [item(r), item(r)], earlier: maybe(r, 'o1') }) as never,
      };
    case 5:
      return { kind: 'earlierFailed', cursor: viewer.loadingEarlier ?? 'o3' };
    case 6:
      return {
        kind: 'desktop',
        desktop: maybe(r, {
          ...DESKTOP,
          chat,
          tasks: maybe(r, [
            {
              id: 'a',
              steps: maybe(r, [
                { id: 's', state: 'done', tool: 'mcp__team__delegate', output: '{"job":"j2"}' },
              ]),
            },
          ]),
          usage: maybe(r, {}),
        }) as never,
      };
    case 7:
      return { kind: 'seen' };
    default:
      return {
        kind: 'events',
        batch: maybe(r, {
          chat: maybe(r, chat),
          epoch: r.next() < 0.9 ? viewer.epoch : 'epochX',
          events: maybe(r, eventsFrom(r, viewer)),
          next: viewer.next + r.below(3),
        }),
      };
  }
}
