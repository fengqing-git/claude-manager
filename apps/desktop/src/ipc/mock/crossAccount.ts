// The organizations the sample accounts' sign-ins belong to, as Claude Code records them, and its
// question about a conversation another account started (`docs/cross-account.md`).
import type {
  AccountDialogReason,
  ClaudeEngineState,
  ClaudeOrganization,
  DesktopAccountDialog,
} from '../types';
import { ids, type MockState } from './fixtures';

export const ACME: ClaudeOrganization = {
  id: '3b7e5d2a-6c41-4f8e-9a0d-1e2f3a4b5c6d',
  name: 'Acme',
};
/** A personal organization, named the way Claude names one. */
export const PERSONAL_ORGANIZATION: ClaudeOrganization = {
  id: '9c8d7e6f-5a4b-4c3d-8e2f-1a0b9c8d7e6f',
  name: "hello@example.net's Organization",
};

const OUT: ClaudeEngineState = { state: 'signed_out' };

/** Work and Research sign in to Acme with an email each; Personal to an organization of its own. */
export function addSampleOrganizations(state: MockState): void {
  const signIn = (id: string, email: string, organization: ClaudeOrganization) => {
    const entry = state.instances.find((each) => each.instance.id === id);
    if (!entry) return;
    entry.status = {
      ...entry.status,
      signedInAs: email,
      engines: { cli: { state: 'ready', email, organization }, desktop: OUT, auto: 'cli' },
    };
  };
  signIn(ids.work, 'me@example.com', ACME);
  signIn(ids.research, 'lab@example.org', ACME);
  signIn(ids.personal, 'hello@example.net', PERSONAL_ORGANIZATION);
}

const REASONS: readonly AccountDialogReason[] = [
  'notAgreed',
  'otherOrganization',
  'stopped',
  'unknown',
];

/**
 * `?accountDialog=unknown` (or `notAgreed`, `otherOrganization`, `stopped`; `nobody`: a screen
 * that named nobody): every chat tab that took a saved conversation up asks about one Research
 * started, and the app left it to the person.
 */
export function accountDialogFromUrl(): DesktopAccountDialog | null {
  if (typeof window === 'undefined') return null;
  const value = new URLSearchParams(window.location.search).get('accountDialog');
  if (value === 'nobody') return { reason: 'unknown' };
  const reason = REASONS.find((each) => each === value);
  if (!reason) return null;
  return {
    reason,
    startedAs:
      reason === 'otherOrganization'
        ? `hello@example.net (${PERSONAL_ORGANIZATION.name})`
        : 'lab@example.org (Acme)',
    signedInAs: 'me@example.com (Acme)',
    ...(reason === 'notAgreed' ? { organization: ACME.id } : {}),
  };
}
