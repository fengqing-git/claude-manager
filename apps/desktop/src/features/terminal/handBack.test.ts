import { describe, expect, it } from 'vitest';
import type { ChatHost, ChatHostQuery, UpdateChatHost } from '@/ipc/types';
import { giveBack } from './handBack';
import { fakeClient, liveHost } from './heldTestKit';

const RECORD = { madeFor: 'phone' };

describe('giving a host back to whom the background service made it for', () => {
  it('finds one that ended meanwhile, which the first answer may leave out', async () => {
    const taken = liveHost({ id: 'tab-p' });
    const now: ChatHost = {
      ...taken,
      revision: 5,
      state: { kind: 'ended', endedBy: 'exited' },
    };
    const newer = liveHost({ id: 'newer' }, { next: 'p1' });
    const { client } = fakeClient((method, params) => {
      if (method === 'chatHost.list') return (params as ChatHostQuery).after ? [now] : [newer];
      const { revision } = params as UpdateChatHost;
      if (revision !== now.revision) throw { code: 'conflict', message: 'changed' };
      return now;
    });
    expect(await giveBack(client, taken, RECORD)).toBe(true);
    expect(client.call).toHaveBeenLastCalledWith('chatHost.update', {
      host: taken.id,
      record: RECORD,
      revision: 5,
    });
  });
});
