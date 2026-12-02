// Whatever the daemon sends, in whatever order and shape, the viewer neither throws nor gets
// stuck, and what it holds stays in order and in bounds; the projection never throws either.
import { describe, expect, it } from 'vitest';
import { applyViewerInput, type ChatViewer, createViewer, requestEarlier } from './chatViewer';
import { chatRef, INSTANCE } from './fixtures/daemonLog';
import { WORDS } from './fixtures/desktopFrame';
import { input, random, snapshot } from './fixtures/fuzzInputs';
import { KEPT_ITEMS, MAX_EXTRA_CARDS } from './limits';
import { toChatState } from './toChatState';
import { activateView, INITIAL_VIEW } from './viewState';

/** In the order they show: by place, which an older page sets below all held, then by id. */
function isInOrder(viewer: ChatViewer): boolean {
  const ids = new Set<string>();
  for (let index = 0; index < viewer.entries.length; index += 1) {
    const entry = viewer.entries[index];
    const before = viewer.entries[index - 1];
    if (!entry || ids.has(entry.item.id)) return false;
    ids.add(entry.item.id);
    if (
      before &&
      (before.place > entry.place ||
        (before.place === entry.place && before.item.id > entry.item.id))
    ) {
      return false;
    }
  }
  return true;
}

describe('a viewer fed anything', () => {
  it('never throws, never goes back, and keeps its items in order and in bounds', () => {
    const view = activateView(INITIAL_VIEW, '2.1.330');
    const met = { rows: 0, applied: 0, skipped: 0, reopens: 0, ends: 0 };
    for (let seed = 1; seed <= 3000; seed += 1) {
      const r = random(seed);
      let viewer = createViewer({ instance: INSTANCE, session: chatRef().session });
      viewer = applyViewerInput(viewer, {
        kind: 'opened',
        opened: snapshot(random(seed + 9e6)) as never,
      }).viewer;
      for (let step = 0; step < 25; step += 1) {
        const given = input(r, viewer);
        const before = viewer;
        let after: ChatViewer;
        try {
          const applied = applyViewerInput(viewer, given);
          after = applied.viewer;
          if (r.next() < 0.1) after = requestEarlier(after).viewer;
          met.rows += toChatState(after, view, WORDS).items.length;
          met.reopens += applied.actions.filter((action) => action.kind === 'reopen').length;
          met.ends += applied.actions.filter((action) => action.kind === 'ended').length;
        } catch (error) {
          throw new Error(`seed ${seed}, step ${step}, ${given.kind}: ${String(error)}`);
        }
        const isSameLog = after.epoch === before.epoch && after.chat === before.chat;
        if (isSameLog && given.kind !== 'opened')
          expect(after.next, `seed ${seed}`).toBeGreaterThanOrEqual(before.next);
        expect(isInOrder(after), `seed ${seed}, step ${step}`).toBe(true);
        expect(after.entries.length).toBeLessThanOrEqual(KEPT_ITEMS + MAX_EXTRA_CARDS);
        if (after.next > before.next && isSameLog) met.applied += after.next - before.next;
        met.skipped += Math.max(0, after.skipped - before.skipped);
        viewer = after;
      }
    }
    // The inputs reached every path: rows drawn, events applied and stepped over, opens asked for.
    for (const [what, times] of Object.entries(met)) expect(times, what).toBeGreaterThan(500);
  });
});
