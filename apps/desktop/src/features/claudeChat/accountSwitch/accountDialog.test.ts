import { describe, expect, it } from 'vitest';
import { toDesktopFields } from '../viewer/toDesktopState';

const read = (accountDialog: unknown) => toDesktopFields({ accountDialog }).accountDialog;

describe('Claude Code’s question about another account’s conversation, as the frame tells it', () => {
  it('keeps who started it, who is signed in, and the organization to agree for', () => {
    expect(
      read({
        reason: 'notAgreed',
        startedAs: 'lab@example.org (Acme)',
        signedInAs: 'me@example.com (Acme)',
        organization: '3b7e5d2a-6c41-4f8e-9a0d-1e2f3a4b5c6d',
      }),
    ).toEqual({
      reason: 'notAgreed',
      startedAs: 'lab@example.org (Acme)',
      signedInAs: 'me@example.com (Acme)',
      organization: '3b7e5d2a-6c41-4f8e-9a0d-1e2f3a4b5c6d',
    });
  });

  it('reads a reason it does not know, and names it was not given, as nothing more', () => {
    expect(read({ reason: 'somethingNewer', startedAs: ' ', organization: 'x' })).toEqual({
      reason: 'unknown',
      startedAs: null,
      signedInAs: null,
      organization: null,
    });
    expect(read({ reason: 'stopped', organization: 'x' })?.organization).toBeNull();
  });

  it('is nothing while Claude Code asks nothing', () => {
    expect(read(undefined)).toBeNull();
    expect(toDesktopFields(null).accountDialog).toBeNull();
  });
});
