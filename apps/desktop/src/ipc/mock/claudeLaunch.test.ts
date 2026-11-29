import { describe, expect, it } from 'vitest';
import { readClaudeLaunch } from './claudeLaunch';

const settings = (value: object) => ['--settings', JSON.stringify(value)];

describe('what the mock reads from a starting claude’s arguments', () => {
  it('finds nothing in a plain start', () => {
    expect(readClaudeLaunch([])).toEqual({
      rendezvous: null,
      worktree: null,
      resume: null,
      sessionId: null,
      baseRef: null,
      model: null,
      effort: null,
    });
  });

  it('reads the bridge and the base from the settings, and the worktree’s name', () => {
    const args = [
      '--plugin-dir',
      '/mock/plugin',
      ...settings({ worktree: { baseRef: 'head' }, env: { CM_RENDEZVOUS: '/mock/r.json' } }),
      '--permission-mode',
      'default',
      '--worktree',
      'fix-login',
    ];
    expect(readClaudeLaunch(args)).toEqual({
      rendezvous: '/mock/r.json',
      worktree: { name: 'fix-login' },
      resume: null,
      sessionId: null,
      baseRef: 'head',
      model: null,
      effort: null,
    });
  });

  it('reads the effort the session starts at', () => {
    expect(readClaudeLaunch(['--effort', 'max', '--resume', 'x']).effort).toBe('max');
    expect(readClaudeLaunch(['--effort']).effort).toBeNull();
  });

  it('reads the model the session starts on', () => {
    expect(readClaudeLaunch(['--model', 'sonnet', '--permission-mode', 'plan']).model).toBe(
      'sonnet',
    );
    expect(readClaudeLaunch(['--model', '--resume', 'x']).model).toBeNull();
  });

  it('takes a worktree flag at the end, or before another flag, as one without a name', () => {
    expect(readClaudeLaunch(['--worktree']).worktree).toEqual({ name: null });
    expect(readClaudeLaunch(['-w', '--permission-mode', 'plan']).worktree).toEqual({ name: null });
  });

  it('reads the session to resume, with or without a worktree after it', () => {
    const id = '00000000-0000-4000-8000-000000000001';
    expect(readClaudeLaunch(['--resume', id])).toMatchObject({ resume: id, worktree: null });
    expect(readClaudeLaunch(['--resume', id, '--worktree', 'a'])).toMatchObject({
      resume: id,
      worktree: { name: 'a' },
    });
  });

  it('ignores settings that are not an object, and a base it does not know', () => {
    expect(readClaudeLaunch(['--settings', 'not json'])).toMatchObject({ rendezvous: null });
    expect(readClaudeLaunch(settings([1, 2]))).toMatchObject({ rendezvous: null, baseRef: null });
    expect(readClaudeLaunch(settings({ worktree: { baseRef: 'main' }, env: 3 }))).toMatchObject({
      rendezvous: null,
      baseRef: null,
    });
  });
});
