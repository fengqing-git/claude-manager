import { describe, expect, it } from 'vitest';
import type { TeamJobState } from '@/ipc/types';
import { defaultWhen, hintKey, steerMode, urgentWhen } from './steerMode';

const job = (state: TeamJobState, cleaned?: boolean) => ({ state, cleaned });
const LIVE = { isLive: true, canContinue: true };
const QUEUED = { isLive: false, canContinue: true };
const ENDED = { isLive: true, canContinue: false };

describe('how a message reaches the helper', () => {
  it('goes now to a helper that reads as it works, in every running state', () => {
    for (const state of ['starting', 'working', 'pausing'] as const) {
      const mode = steerMode(job(state), LIVE);
      expect(mode).toEqual({ kind: 'live' });
      expect([defaultWhen(mode), urgentWhen(mode)]).toEqual(['now', 'now']);
    }
  });

  it('waits for the step to end by default, or interrupts, for one that can’t', () => {
    const mode = steerMode(job('working'), QUEUED);
    expect(mode).toEqual({ kind: 'queued' });
    expect([defaultWhen(mode), urgentWhen(mode)]).toEqual(['after_run', 'interrupt']);
  });

  it('starts another run once the task stopped, if it can go on', () => {
    expect(steerMode(job('paused'), QUEUED)).toEqual({ kind: 'followUp', isPaused: true });
    expect(hintKey(steerMode(job('paused'), QUEUED))).toBe('paused');
    expect(hintKey(steerMode(job('done'), LIVE))).toBe('followUp');
    expect(hintKey(steerMode(job('failed'), LIVE))).toBe('followUp');
    expect(defaultWhen(steerMode(job('done'), QUEUED))).toBe('now');
  });

  it('closes for good on a cancelled or cleaned task, or one that can’t go on', () => {
    expect(hintKey(steerMode(job('cancelled'), null))).toBe('cancelled');
    expect(hintKey(steerMode(job('done', true), LIVE))).toBe('cleaned');
    expect(hintKey(steerMode(job('done'), ENDED))).toBe('cannotContinue');
    expect(steerMode(job('working'), null)).toEqual({ kind: 'loading' });
  });
});
