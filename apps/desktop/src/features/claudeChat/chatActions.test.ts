import { beforeEach, describe, expect, it, vi } from 'vitest';
import { escapeChat } from './chatActions';
import { patchChat, showChat } from './chatTestKit';
import { stopTurn } from './viewer/daemonChat';

vi.mock('./viewer/daemonChat', async (original) => ({
  ...(await original<typeof import('./viewer/daemonChat')>()),
  stopTurn: vi.fn(),
}));

const TAB = 'tab';

beforeEach(() => {
  vi.clearAllMocks();
  showChat(TAB);
});

describe('Esc with no card waiting', () => {
  it('stops a turn that runs, and one that has not started yet', () => {
    patchChat(TAB, { isRunning: true, awaitingTurn: false });
    expect(escapeChat(TAB)).toBe(true);
    expect(stopTurn).toHaveBeenCalledTimes(1);
    patchChat(TAB, { isRunning: false, awaitingTurn: true });
    expect(escapeChat(TAB)).toBe(true);
    expect(stopTurn).toHaveBeenCalledTimes(2);
    expect(stopTurn).toHaveBeenLastCalledWith(TAB);
  });

  it('is left alone while nothing is under way', () => {
    patchChat(TAB, { isRunning: false, awaitingTurn: false });
    expect(escapeChat(TAB)).toBe(false);
    expect(stopTurn).not.toHaveBeenCalled();
  });
});
