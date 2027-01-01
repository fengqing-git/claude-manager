import { describe, expect, it } from 'vitest';
import type { ClaudeEngineState } from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { organizationsOf } from './organizations';

const ACME = { id: 'acme', name: 'Acme' };

function withCli(cli: ClaudeEngineState) {
  const view = sampleInstance('personal');
  view.status.engines = { cli, desktop: { state: 'signed_out' }, auto: 'cli' };
  return view;
}

describe('the organizations of the accounts’ sign-ins', () => {
  it('has who is signed in', () => {
    const view = withCli({ state: 'ready', email: 'me@example.com', organization: ACME });
    expect(organizationsOf([view], [])).toMatchObject([
      { id: 'acme', name: 'Acme', logins: [{ email: 'me@example.com' }] },
    ]);
  });

  it('has none for a key, though an account from before is still named', () => {
    const before = { email: 'me@example.com', organization: ACME };
    expect(organizationsOf([withCli({ state: 'ready', signInKind: 'api' })], [])).toEqual([]);
    const view = withCli({ state: 'ready', signInKind: 'api', ...before });
    expect(organizationsOf([view], [])).toEqual([]);
  });
});
