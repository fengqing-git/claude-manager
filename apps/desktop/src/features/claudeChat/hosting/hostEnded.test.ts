import { describe, expect, it } from 'vitest';
import { hostEndedKey, hostResumedKey } from './hostEnded';

describe('why a conversation stopped while the app was away', () => {
  it('is named as it says, an unknown reason as ended', () => {
    expect(hostEndedKey('instance_stopping')).toBe('chat.host.ended.instanceStopping');
    expect(hostEndedKey('nonsense')).toBe('chat.host.ended.exited');
  });

  it('tells one that went on in Claude Desktop from one that ended', () => {
    expect(hostEndedKey('claude_desktop')).toBe('chat.host.ended.claudeDesktop');
    expect(hostResumedKey('claude_desktop')).toBe('chat.host.resumed.claudeDesktop');
  });
});
