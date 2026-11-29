import { describe, expect, it } from 'vitest';
import { createMockConnection } from '.';
import { ids } from './fixtures';
import { mockSessionId } from './scripts/chatHistory';

describe('mock conversation sync', () => {
  it('names only the sessions an account started', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const origins = await client.call('conversations.origins', {
      sessions: [mockSessionId(2), mockSessionId(3), 'not-a-sample'],
    });
    expect(origins).toEqual([{ session: mockSessionId(2), instance: ids.personal }]);
    await expect(
      client.call('conversations.origins', { sessions: Array(1001).fill(mockSessionId(1)) }),
    ).rejects.toMatchObject({ apiError: { code: 'invalid_request' } });
    dispose();
  });

  it('has a session open only where something runs', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    expect(await client.call('conversations.inUse', { session: mockSessionId(2) })).toEqual([
      { instance: ids.personal, busy: true },
    ]);
    expect(await client.call('conversations.inUse', { session: mockSessionId(3) })).toEqual([
      { busy: false },
    ]);
    await client.call('instance.stop', { instance: ids.personal, force: false });
    expect(await client.call('conversations.inUse', { session: mockSessionId(2) })).toEqual([]);
    dispose();
  });

  it('says for every account how its sync is doing', async () => {
    const { client, scenarios, dispose } = createMockConnection({ live: false, latency: 0 });
    const states = async () =>
      Object.fromEntries(
        (await client.call('conversations.status', null)).map((status) => [
          status.instance,
          [status.state, status.projects, status.problem],
        ]),
      );
    expect(await states()).toEqual({
      [ids.work]: ['syncing', 4, null],
      [ids.personal]: ['syncing', 3, null],
      [ids.clientA]: ['stopped', null, null],
      [ids.research]: ['off', null, null],
    });
    scenarios.conversationSyncProblem(1, 'migrationIncomplete');
    scenarios.conversationSyncProblem(2, 'notMounted');
    const [work, personal] = await client.call('conversations.status', null);
    expect(work).toMatchObject({ state: 'syncing', projects: 4, problem: 'migrationIncomplete' });
    expect(work?.error).toMatch(/could not be moved in/);
    expect(personal).toMatchObject({ state: 'failed', projects: null, problem: 'notMounted' });
    await client.call('prefs.update', { conversationSync: false });
    expect(Object.values(await states()).every(([state]) => state === 'off')).toBe(true);
    dispose();
  });
});
