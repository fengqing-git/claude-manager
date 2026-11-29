import { afterEach, describe, expect, it } from 'vitest';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { watchedConversations } from './watching';

const tab = (id: string, patch: object) => ({
  id,
  slot: 1,
  kind: 'claude',
  cwd: '/Users/me/app',
  chat: true,
  title: 'app',
  phase: 'ready',
  exitCode: null,
  endedByStop: false,
  error: null,
  ...patch,
});

afterEach(() => {
  useTerminalStore.setState({ tabs: {} });
});

describe('the conversations a window shows', () => {
  it('are the running Claude tabs’ sessions, in the chat view or the terminal', () => {
    useTerminalStore.setState({
      tabs: {
        a: tab('a', { resume: 's-terminal' }),
        b: tab('b', { resume: 's-old', fork: true }),
        c: tab('c', { resume: 's-ended', phase: 'exited' }),
        d: tab('d', { kind: 'shell' }),
      },
    } as never);
    expect(watchedConversations()).toEqual(['s-terminal']);
  });
});
