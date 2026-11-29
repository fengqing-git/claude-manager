import { describe, expect, it } from 'vitest';
import type { ChatHost } from '@/ipc/types';
import { FakeChatClient, freshHost } from '../viewer/daemonTestKit';
import { chatRef, INSTANCE, SESSION } from '../viewer/fixtures/daemonLog';
import { openPlaces } from './useContinueSession';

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
});
