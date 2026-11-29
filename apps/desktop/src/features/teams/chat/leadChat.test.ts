import { afterAll, afterEach, describe, expect, it, vi } from 'vitest';
import { linkOf } from '@/features/claudeChat/viewer/daemonLink';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/test/fixtures';
import { bindLeadChat, leadChatKey, releaseLeadChat } from './leadChat';

const key = leadChatKey('o9test');
const chat = { instance: ids.personal, session: '0192f7a0-0006-7000-8000-00000000b001' };
const connection = createMockConnection({ live: false, latency: 0 });

afterEach(() => releaseLeadChat(key));
afterAll(() => connection.dispose());

describe('a goal’s conversation', () => {
  it('is watched again when its watch ended, and left alone while it runs', () => {
    bindLeadChat(key, connection.client, chat);
    const link = linkOf(key);
    if (!link) throw new Error('no link');
    const watch = vi.spyOn(link.calls, 'watch');
    bindLeadChat(key, connection.client, chat);
    expect(watch).not.toHaveBeenCalled();
    // The lead's Linux stopped: the watch ended.
    link.watch?.close();
    link.watch = null;
    bindLeadChat(key, connection.client, chat);
    expect(watch).toHaveBeenCalledTimes(1);
    expect(linkOf(key)?.watch).not.toBeNull();
  });
});
