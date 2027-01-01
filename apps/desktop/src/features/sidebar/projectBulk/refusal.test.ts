import { describe, expect, it } from 'vitest';
import { apiError } from '@/ipc/errors';
import { reachOf } from './refusal';

describe('whom a refusal keeps back beside the one it was given to', () => {
  it('is everybody where the account has no room for another conversation', () => {
    expect(reachOf(apiError('chat_limit_reached', 'full', { limit: '20' }))).toBe('all');
  });

  it('is those with the same agent where only that one has no room', () => {
    const full = apiError('chat_limit_reached', 'full', { provider: 'Antigravity', limit: '2' });
    expect(reachOf(full)).toBe('agent');
  });

  it('is nobody where it is about that conversation alone', () => {
    expect(reachOf(apiError('provider_conversation_missing', 'gone'))).toBeNull();
    expect(reachOf(null)).toBeNull();
  });
});
