import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { InstanceState, InstanceView } from '@/ipc/types';
import { codexAlone, pretendWindowShown, sampleInstance } from '@/test/fixtures';
import { useFreshEngines } from './useFreshEngines';

vi.mock('@/ipc/DaemonProvider', () => ({ useDaemon: vi.fn() }));

const SECOND = 1000;
const MINUTE = 60 * SECOND;

const at = (view: InstanceView, state: InstanceState): InstanceView => ({
  ...view,
  status: { ...view.status, state },
});
const WORK = at(sampleInstance('work'), { kind: 'running' });
const PERSONAL = at(sampleInstance('personal'), { kind: 'running' });

describe('what an account’s Claude is signed in with', () => {
  const call = vi.fn();
  const read = () => call.mock.calls.map(([method, { instance }]) => `${method} ${instance}`);
  const reads = (...views: InstanceView[]) =>
    views.map(({ instance }) => `engine.refresh ${instance.id}`);
  const advance = (ms: number) => act(() => vi.advanceTimersByTimeAsync(ms));
  const focus = (isInFront: boolean) =>
    act(() => {
      vi.mocked(document.hasFocus).mockReturnValue(isInFront);
      window.dispatchEvent(new Event(isInFront ? 'focus' : 'blur'));
    });
  const look = (view: InstanceView | null) =>
    renderHook((props: { view: InstanceView | null }) => useFreshEngines(props.view), {
      initialProps: { view },
    });

  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(document, 'hasFocus').mockReturnValue(true);
    call.mockReset();
    call.mockResolvedValue({});
    vi.mocked(useDaemon).mockReturnValue({ call } as never);
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('is read at once, and every minute from then on', async () => {
    const { rerender, unmount } = look(WORK);
    expect(read()).toEqual(reads(WORK));
    await advance(MINUTE - 1);
    expect(read()).toEqual(reads(WORK));
    await advance(1);
    expect(read()).toEqual(reads(WORK, WORK));
    // What the daemon tells of the account meanwhile is no reason to read it again.
    rerender({ view: { ...WORK, status: { ...WORK.status, sessions: 3 } } });
    await advance(MINUTE);
    expect(read()).toEqual(reads(WORK, WORK, WORK));
    unmount();
  });

  it('is not read while the window is not in front, and at once when it is back', async () => {
    const { unmount } = look(WORK);
    focus(false);
    await advance(10 * MINUTE);
    expect(read()).toEqual(reads(WORK));
    focus(true);
    expect(read()).toEqual(reads(WORK, WORK));
    await advance(MINUTE);
    expect(read()).toEqual(reads(WORK, WORK, WORK));
    unmount();
  });

  it('is not read again for a window that was away for a moment', async () => {
    const { unmount } = look(WORK);
    await advance(2 * SECOND);
    focus(false);
    await advance(3 * SECOND);
    focus(true);
    expect(read()).toEqual(reads(WORK));
    focus(false);
    await advance(1);
    focus(true);
    expect(read()).toEqual(reads(WORK, WORK));
    unmount();
  });

  it('is not read while the window is put away', async () => {
    act(() => pretendWindowShown(false));
    const { unmount } = look(WORK);
    await advance(2 * MINUTE);
    expect(read()).toEqual([]);
    act(() => pretendWindowShown(true));
    expect(read()).toEqual(reads(WORK));
    unmount();
  });

  it('is that of the account looked at now, and nobody’s once none is', async () => {
    const { rerender, unmount } = look(WORK);
    await advance(MINUTE / 2);
    rerender({ view: PERSONAL });
    expect(read()).toEqual(reads(WORK, PERSONAL));
    await advance(MINUTE);
    expect(read()).toEqual(reads(WORK, PERSONAL, PERSONAL));
    rerender({ view: null });
    await advance(5 * MINUTE);
    expect(read()).toEqual(reads(WORK, PERSONAL, PERSONAL));
    unmount();
  });

  it('is left alone once nothing shows the account', async () => {
    const { unmount } = look(WORK);
    unmount();
    await advance(5 * MINUTE);
    expect(read()).toEqual(reads(WORK));
  });

  it.each([
    ['is stopped', at(WORK, { kind: 'stopped' })],
    ['has no Claude', codexAlone(WORK)],
  ])('is not read of an account that %s', async (_, view) => {
    const { rerender, unmount } = look(view);
    await advance(5 * MINUTE);
    expect(read()).toEqual([]);
    rerender({ view: WORK });
    expect(read()).toEqual(reads(WORK));
    unmount();
  });

  it('is asked for again after a reading that failed, without a word', async () => {
    call.mockRejectedValue(new Error('its Linux did not answer'));
    const { unmount } = look(WORK);
    await advance(MINUTE);
    expect(read()).toEqual(reads(WORK, WORK));
    unmount();
  });
});
