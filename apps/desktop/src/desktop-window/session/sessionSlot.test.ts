import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BarMessage, SessionMessage } from '../protocol';
import { type MountSession, SessionSlot } from './sessionSlot';

function message(id: string | null): SessionMessage {
  const grant = id
    ? {
        id,
        name: '並肩工作',
        peerLabel: 'Mia Chen',
        connected: true,
        requestedAt: '2026-12-20T06:00:00Z',
      }
    : null;
  return { type: 'session', grant, language: 'zh-TW', platform: 'macos' };
}

function setup(load: () => Promise<MountSession>) {
  const strip = document.createElement('div');
  strip.hidden = true;
  const end = vi.fn(async () => {});
  return { strip, end, slot: new SessionSlot({ strip, end, load }) };
}

const flush = () => vi.advanceTimersByTimeAsync(0);

describe('the session’s strip', () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it('is there at once, its words as soon as their code has loaded, once', async () => {
    const shown: (string | null)[] = [];
    const load = vi.fn(
      async (): Promise<MountSession> => () => ({
        show: (message) =>
          shown.push(message.type === 'session' ? (message.grant?.id ?? null) : ''),
      }),
    );
    const { slot, strip } = setup(load);
    slot.show(message(null));
    expect(load).not.toHaveBeenCalled();

    slot.show(message('a'));
    expect(strip.hidden).toBe(false);
    expect(strip.dataset.bar).toBe('session');
    slot.show(message('b'));
    await flush();
    expect(shown).toEqual(['b']);
    slot.show(message(null));
    expect(strip.hidden).toBe(true);
    await flush();
    expect(shown).toEqual(['b', null]);
    expect(load).toHaveBeenCalledTimes(1);
  });

  it('asks for code that did not load again, for as long as there is a session', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const show = vi.fn();
    const load = vi
      .fn<() => Promise<MountSession>>()
      .mockRejectedValueOnce(new Error('offline'))
      .mockResolvedValue(() => ({ show }));
    const { slot, strip } = setup(load);
    slot.show(message('a'));
    await flush();
    expect(strip.hidden).toBe(false);
    expect(show).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1_000);
    expect(show).toHaveBeenCalledTimes(1);
  });

  it('is there for good in a linked window, in colours of its own', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const linked: BarMessage = {
      type: 'linked',
      label: 'Ada',
      language: 'zh-TW',
      platform: 'macos',
    };
    const show = vi.fn();
    const load = vi
      .fn<() => Promise<MountSession>>()
      .mockRejectedValueOnce(new Error('busy'))
      .mockResolvedValue(() => ({ show }));
    const { slot, strip } = setup(load);
    slot.show(linked);
    expect(strip.hidden).toBe(false);
    expect(strip.dataset.bar).toBe('linked');
    await vi.advanceTimersByTimeAsync(1_000);
    expect(show.mock.calls).toEqual([[linked]]);
    expect(strip.hidden).toBe(false);
  });

  it('passes 「斷開」 on', async () => {
    let press: () => Promise<void> = async () => {};
    const { slot, end } = setup(async () => (_strip, onEnd) => {
      press = () => onEnd('a');
      return { show: () => {} };
    });
    slot.show(message('a'));
    await flush();
    await press();
    expect(end).toHaveBeenCalledWith('a');
  });
});
