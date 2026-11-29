import { describe, expect, it } from 'vitest';
import { launchArgs, launchSettings } from './launchMode';

describe('launchArgs', () => {
  it.each([
    ['bypass', ['--dangerously-skip-permissions']],
    ['default', ['--permission-mode', 'default']],
    ['acceptEdits', ['--permission-mode', 'acceptEdits']],
    ['plan', ['--permission-mode', 'plan']],
    ['auto', ['--permission-mode', 'auto']],
  ] as const)('starts %s with %j', (mode, args) => {
    expect(launchArgs(mode)).toEqual(args);
  });

  it('leaves the CLI its own mode when none is asked for', () => {
    expect(launchArgs(undefined)).toEqual([]);
    expect(launchSettings(undefined)).toEqual({});
  });

  it('answers the startup warning only for full access', () => {
    expect(launchSettings('bypass')).toEqual({ skipDangerousModePermissionPrompt: true });
    expect(launchSettings('plan')).toEqual({});
  });
});
