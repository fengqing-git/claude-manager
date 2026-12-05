import { describe, expect, it } from 'vitest';
import type { CrewWorker } from '@/ipc/types';
import { needsAuthorization, workerAs } from './engines';

const worker: CrewWorker = {
  worker: { account: 'a1' },
  name: 'Personal',
  kind: 'account',
  state: 'resting',
  until: '2026-12-02T12:00:00Z',
  running: ['t1'],
  isLive: true,
};

describe('an account as one of its sign-ins has it', () => {
  it('is Claude Code’s own without a second one, or by the CLI', () => {
    expect(workerAs(worker, 'cli')).toBe(worker);
    expect(workerAs(worker, 'desktop')).toBe(worker);
    const both: CrewWorker = { ...worker, desktop: { state: 'ready' } };
    expect(workerAs(both, 'cli')).toBe(both);
  });

  it('stands as 桌面版’s own says: one at its limit does not rest the other', () => {
    const both: CrewWorker = { ...worker, desktop: { state: 'ready' } };
    const desktop = workerAs(both, 'desktop');
    expect(desktop).toMatchObject({ state: 'ready', name: 'Personal', running: ['t1'] });
    expect(desktop.until).toBeUndefined();
  });

  it('holds new starts only where 桌面版’s own sign-in is nearly full', () => {
    const both: CrewWorker = { ...worker, holdsNewStarts: true, desktop: { state: 'ready' } };
    expect(workerAs(both, 'desktop').holdsNewStarts).toBeUndefined();
    const full: CrewWorker = { ...worker, desktop: { state: 'ready', holdsNewStarts: true } };
    expect(workerAs(full, 'desktop').holdsNewStarts).toBe(true);
  });

  it('waits for the person while it is not authorized', () => {
    const both: CrewWorker = {
      ...worker,
      desktop: { state: 'unavailable', problem: 'needs_authorization' },
    };
    expect(needsAuthorization(workerAs(both, 'desktop'))).toBe(true);
    expect(needsAuthorization(workerAs(both, 'cli'))).toBe(false);
    expect(needsAuthorization(null)).toBe(false);
  });
});
