import { describe, expect, it } from 'vitest';
import type { DaemonEvent } from '../types';
import { createMockConnection } from '.';
import { ids } from './fixtures';
import { mockSessionId } from './scripts/chatHistory';

const sample = () => createMockConnection({ live: false, latency: 0, sampleConversations: true });

describe('the mock conversation index', () => {
  it('lists each account’s conversations newest first, its projects by activity', async () => {
    const { client, dispose } = sample();
    const index = await client.call('conversations.index', { instance: ids.work });
    expect(index.source).toBe('live');
    const times = index.conversations.map((conversation) => Date.parse(conversation.updatedAt));
    expect(times).toEqual([...times].sort((a, b) => b - a));
    expect(index.projects[0]?.path).toBe(index.conversations[0]?.project);
    expect(index.projects.find((project) => project.path.startsWith('/home/'))?.isLinuxOnly).toBe(
      true,
    );
    // An account whose Linux keeps its own conversations and never ran knows none yet.
    const unknown = await client.call('conversations.index', { instance: ids.clientA });
    expect(unknown).toMatchObject({ source: 'unknown', projects: [], conversations: [] });
    dispose();
  });

  it('starts empty for tests that do not ask for the samples', async () => {
    const { client, dispose } = createMockConnection({ live: false, latency: 0 });
    const index = await client.call('conversations.index', { instance: ids.work });
    expect(index).toMatchObject({ projects: [], conversations: [] });
    dispose();
  });

  it('keeps the person’s order of projects, newer ones first, and tells every window', async () => {
    const { client, dispose } = sample();
    const events: DaemonEvent[] = [];
    const stop = client.subscribe((event) => events.push(event));
    const before = await client.call('conversations.index', { instance: ids.work });
    const paths = before.projects.map((project) => project.path);
    const reversed = [...paths].reverse();
    await client.call('conversations.arrangeProjects', { instance: ids.work, projects: reversed });
    const after = await client.call('conversations.index', { instance: ids.work });
    expect(after.projects.map((project) => project.path)).toEqual(reversed);
    expect(after.isArranged).toBe(true);
    expect(events).toContainEqual({
      event: 'conversations.indexChanged',
      data: { instance: ids.work },
    });
    await expect(
      client.call('conversations.arrangeProjects', { instance: ids.work, projects: ['a', 'a'] }),
    ).rejects.toMatchObject({ apiError: { code: 'invalid_request' } });
    stop();
    dispose();
  });

  it('links a sub-session to its parent, and forgets a deleted conversation and its links', async () => {
    const { client, dispose } = sample();
    const child = mockSessionId(7);
    await client.call('conversations.link', {
      instance: ids.work,
      session: child,
      parent: mockSessionId(4),
      title: '升級',
    });
    const linked = await client.call('conversations.index', { instance: ids.work });
    expect(linked.conversations.find((item) => item.session === child)).toMatchObject({
      parent: mockSessionId(4),
      givenTitle: '升級',
    });
    await client.call('conversations.delete', {
      instance: ids.work,
      session: mockSessionId(4),
      stop: false,
    });
    const after = await client.call('conversations.index', { instance: ids.work });
    expect(after.conversations.some((item) => item.session === mockSessionId(4))).toBe(false);
    expect(after.conversations.find((item) => item.session === child)?.parent).toBeUndefined();
    dispose();
  });

  it('fills in only what the account never heard, and never what was taken out', async () => {
    const { client, dispose } = sample();
    const [child, first, second] = [mockSessionId(7), mockSessionId(4), mockSessionId(1)] as const;
    const link = (parent: string | null) =>
      client.call('conversations.link', {
        instance: ids.work,
        session: child,
        parent,
        title: null,
      });
    const fillIn = (parent: string, title: string | null) =>
      client.call('conversations.fillInLinks', {
        instance: ids.work,
        links: [{ session: child, parent, title }],
      });
    const indexed = async () => {
      const { conversations } = await client.call('conversations.index', { instance: ids.work });
      return conversations.find((item) => item.session === child);
    };
    await fillIn(first, '升級');
    expect(await indexed()).toMatchObject({ parent: first, givenTitle: '升級' });
    await link(second);
    await fillIn(first, null);
    // The title it was started with stays where none is given.
    expect(await indexed()).toMatchObject({ parent: second, givenTitle: '升級' });
    await expect(
      client.call('conversations.link', {
        instance: ids.work,
        session: second,
        parent: child,
        title: null,
      }),
    ).rejects.toMatchObject({ apiError: { code: 'invalid_request' } });
    await link(null);
    await fillIn(first, null);
    expect((await indexed())?.parent).toBeUndefined();
    dispose();
  });
});
