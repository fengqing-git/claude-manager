import { describe, expect, it, vi } from 'vitest';
import type { ChatHost } from '@/ipc/types';
import { FakeChatClient, freshHost } from '../viewer/daemonTestKit';
import { chatRef, INSTANCE, SESSION } from '../viewer/fixtures/daemonLog';
import { findOpenPlaces, openPlaces } from './useContinueSession';

const OTHER = '99999999-aaaa-4333-8444-555555555555';

const daemonHost: ChatHost = {
  ...freshHost('phone-host', INSTANCE),
  record: { madeFor: 'phone' },
  engine: 'daemon',
  chat: chatRef(),
  terminal: { state: { kind: 'running' }, first: 0, next: 0, size: null, hasViewer: false },
};

describe('where a conversation to take up is open', () => {
  it('asks nothing about one the background service runs: the tab joins it there', async () => {
    const fake = new FakeChatClient()
      .answer('chatHost.list', () => [daemonHost])
      .answer('conversations.inUse', () => [{ instance: INSTANCE, busy: true }]);
    expect(await openPlaces(fake as never, SESSION, INSTANCE)).toEqual([]);
    expect(fake.sent('conversations.inUse')).toEqual([]);
  });

  it('says where else it is open otherwise, as before', async () => {
    const fake = new FakeChatClient()
      .answer('chatHost.list', () => [
        { ...daemonHost, chat: chatRef('99999999-2222-4333-8444-555555555555') },
      ])
      .answer('conversations.inUse', () => [{ busy: false }]);
    expect(await openPlaces(fake as never, SESSION, INSTANCE)).toEqual([{ busy: false }]);
    const unknown = new FakeChatClient().answer('conversations.inUse', () => [{ busy: true }]);
    expect(await openPlaces(unknown as never, SESSION)).toEqual([{ busy: true }]);
  });

  it('has the way to it in another account, and to no other place', async () => {
    const places = [
      { instance: OTHER, busy: true },
      { instance: INSTANCE, busy: false },
      { instance: OTHER, busy: false, desktop: true },
      { busy: false },
    ];
    const fake = new FakeChatClient().answer('conversations.inUse', () => places);
    const chat = { instance: OTHER, session: SESSION };
    expect(await openPlaces(fake as never, SESSION, INSTANCE)).toEqual([
      { ...places[0], chat },
      ...places.slice(1),
    ]);
    // Nobody knows which account asks: any of them may be it.
    expect(await openPlaces(fake as never, SESSION)).toEqual(places);
  });

  it('tells a place nobody could name from no place, and holds nothing up either way', async () => {
    const failing = { call: () => Promise.reject(new Error('no answer')) };
    expect(await findOpenPlaces(failing as never, SESSION)).toBeNull();
    expect(await openPlaces(failing as never, SESSION)).toEqual([]);

    vi.useFakeTimers();
    try {
      const silent = { call: () => new Promise(() => {}) };
      const asked = findOpenPlaces(silent as never, SESSION);
      await vi.advanceTimersByTimeAsync(4000);
      expect(await asked).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});
