// How an account's Antigravity can stand in the preview, each by a name for `?agy=` and tests.
import { apiError } from '../../errors';
import type {
  ApiError,
  ErrorCode,
  ProviderProblem,
  ProviderSetup,
  ProviderSignIn,
  ProviderSignInKind,
  ProviderSignInStep,
  ProviderStatus,
} from '../../types';

export const MOCK_AGY = 'antigravity';
export const MOCK_AGY_VERSION = '1.6.6';
export const MOCK_AGY_EMAIL = 'dev@example.com';
export const MOCK_AGY_HOST = 'gateway.example.com';
export const MOCK_AGY_CHATS = 2;
export const MOCK_AGY_STARTER = 'Antigravity Starter Quota';
export const MOCK_AGY_SET_ASIDE = '~/.gemini/removed-antigravity-cli';

/** `none`: the account has no Antigravity. */
export const MOCK_AGY_CASES = [
  'none',
  'waiting',
  'installing',
  'installingUnmeasured',
  'installFailed',
  /** Installed, but its program does not run. */
  'startFailed',
  'unread',
  'signedOut',
  'startingSignIn',
  'preparingBrowser',
  'browserSignIn',
  'codeSignIn',
  'checkingSignIn',
  'signInFailed',
  'signInExpired',
  'codeWrong',
  'signInSlow',
  'apiKey',
  /** A key that goes to an address of the person's own. */
  'apiKeyOwnAddress',
  'account',
  'accountNoPlan',
  /** On the plan that comes with nothing paid for. */
  'accountStarter',
  'accountUnnamed',
  'ended',
  /** In an account that came in a copy: not started here yet, and since. */
  'leftBehindWaiting',
  'leftBehind',
  'suspended',
  /** So says whoever is at an address of the person's own. */
  'suspendedOwnAddress',
  'keyRefused',
  'keyRefusedOwnAddress',
  'settingsBroken',
  'moreChats',
  'unknown',
] as const;
export type MockAgyCase = (typeof MOCK_AGY_CASES)[number];

/**
 * How the next sign-in goes: well, or one of the ways it does not. `installs` has the account's
 * Chrome installed first and then goes well; with `installFails` it cannot be. `waits`: nobody
 * finishes it. `keyNotSaved`: the sandbox does not take the key.
 */
export const MOCK_AGY_SIGN_IN_ENDS = [
  'done',
  'installs',
  'installFails',
  'refused',
  'codeWrong',
  'slow',
  'expired',
  'waits',
  'keyNotSaved',
] as const;
export type MockAgySignInEnd = (typeof MOCK_AGY_SIGN_IN_ENDS)[number];

export const agyError = (
  code: ErrorCode,
  message: string,
  params?: Record<string, string>,
): ApiError => apiError(code, message, { provider: 'Antigravity', ...params });

export const AGY_NOT_DOWNLOADED = agyError(
  'provider_not_installed',
  'Antigravity is not installed in this account',
  { detail: 'downloading Antigravity failed: connection reset by peer' },
);
export const AGY_NOT_STARTED = agyError('provider_failed', 'Antigravity did not start', {
  detail: 'agy exited with status 1',
});
export const AGY_SIGN_IN_EXPIRED = agyError(
  'provider_sign_in_timed_out',
  'nobody signed in to Antigravity in time',
);
export const AGY_SIGN_IN_REFUSED = agyError(
  'provider_sign_in_failed',
  'Google refused the sign-in',
  { reason: 'refused', detail: 'access_denied' },
);
export const AGY_CODE_WRONG = agyError('provider_sign_in_failed', 'the code was not accepted', {
  reason: 'code',
  detail: 'invalid_grant',
});
export const AGY_SIGN_IN_SLOW = agyError(
  'provider_sign_in_failed',
  'Google did not answer in time',
  { reason: 'slow', detail: 'context deadline exceeded' },
);
export const AGY_KEY_NOT_SAVED = agyError('provider_failed', 'the key could not be stored', {
  detail: 'No space left on device',
});

export const SUSPENDED: ProviderProblem = {
  kind: 'suspended',
  words:
    'This service has been disabled in this account for violation of Terms of Service. Please submit an appeal to continue using this product.',
  at: '2026-12-31T04:00:00Z',
};
export const KEY_REFUSED: ProviderProblem = {
  kind: 'keyRefused',
  words: 'Error 401, Message: API key not valid. Please pass a valid API key.',
  at: '2026-12-31T04:00:00Z',
};
export const SETTINGS_BROKEN: ProviderProblem = {
  kind: 'settingsBroken',
  file: '/home/claude/.gemini/antigravity-cli/settings.json',
  words: "invalid character '}' looking for beginning of object key string",
};

const READY: ProviderSetup = { kind: 'ready' };
const OUT: ProviderSignIn = { kind: 'signedOut' };
const KEY: ProviderSignIn = { kind: 'apiKey' };
const KEY_ELSEWHERE: ProviderSignIn = { kind: 'apiKey', host: MOCK_AGY_HOST };
export const AGY_ACCOUNT: ProviderSignIn = {
  kind: 'account',
  email: MOCK_AGY_EMAIL,
  plan: 'Google AI Pro',
};

const ready = (signIn: ProviderSignIn, more: Partial<ProviderStatus> = {}): ProviderStatus => ({
  provider: MOCK_AGY,
  setup: READY,
  version: MOCK_AGY_VERSION,
  signIn,
  chatLimit: { limit: MOCK_AGY_CHATS, usual: MOCK_AGY_CHATS },
  ...more,
});

const under = (
  setup: ProviderSetup,
  signIn: ProviderSignIn = { kind: 'unread' },
): ProviderStatus => ({
  provider: MOCK_AGY,
  setup,
  signIn,
  chatLimit: { limit: MOCK_AGY_CHATS, usual: MOCK_AGY_CHATS },
});

/** What `which` is at `now`; null for an account without Antigravity. */
export function agyCase(which: MockAgyCase, now: string): ProviderStatus | null {
  const signing = (way: ProviderSignInKind, step: ProviderSignInStep): ProviderStatus =>
    ready(OUT, { signingIn: { way, step, startedAt: now } });
  switch (which) {
    case 'none':
      return null;
    case 'waiting':
      return under({ kind: 'waiting' });
    case 'installing':
      return under({ kind: 'installing', percent: 42 });
    case 'installingUnmeasured':
      return under({ kind: 'installing' });
    case 'installFailed':
      return under({ kind: 'failed', error: AGY_NOT_DOWNLOADED });
    case 'startFailed':
      return ready(KEY, { setup: { kind: 'failed', error: AGY_NOT_STARTED } });
    case 'unread':
      return ready({ kind: 'unread' });
    case 'signedOut':
      return ready(OUT);
    case 'startingSignIn':
      return signing('browser', { kind: 'starting', isPreparingBrowser: false });
    case 'preparingBrowser':
      return signing('browser', { kind: 'starting', isPreparingBrowser: true });
    case 'browserSignIn':
      return signing('browser', { kind: 'waiting' });
    case 'codeSignIn':
      return signing('code', { kind: 'waiting' });
    case 'checkingSignIn':
      return signing('code', { kind: 'checking' });
    case 'signInFailed':
      return signing('browser', { kind: 'failed', error: AGY_SIGN_IN_REFUSED });
    case 'signInExpired':
      return signing('browser', { kind: 'failed', error: AGY_SIGN_IN_EXPIRED });
    case 'codeWrong':
      return signing('code', { kind: 'failed', error: AGY_CODE_WRONG });
    case 'signInSlow':
      return signing('code', { kind: 'failed', error: AGY_SIGN_IN_SLOW });
    case 'apiKey':
      return ready(KEY);
    case 'apiKeyOwnAddress':
      return ready(KEY_ELSEWHERE);
    case 'account':
      return ready(AGY_ACCOUNT);
    case 'accountNoPlan':
      return ready({ kind: 'account', email: MOCK_AGY_EMAIL });
    case 'accountStarter':
      return ready({ kind: 'account', email: MOCK_AGY_EMAIL, plan: MOCK_AGY_STARTER });
    case 'accountUnnamed':
      return ready({ kind: 'account' });
    case 'ended':
      return ready({ kind: 'ended', email: MOCK_AGY_EMAIL });
    case 'leftBehindWaiting':
      return under({ kind: 'waiting' }, { kind: 'leftBehind' });
    case 'leftBehind':
      return ready({ kind: 'leftBehind' });
    case 'suspended':
      return ready(AGY_ACCOUNT, { problem: SUSPENDED });
    case 'suspendedOwnAddress':
      return ready(KEY_ELSEWHERE, { problem: SUSPENDED });
    case 'keyRefused':
      return ready(KEY, { problem: KEY_REFUSED });
    case 'keyRefusedOwnAddress':
      return ready(KEY_ELSEWHERE, { problem: KEY_REFUSED });
    case 'settingsBroken':
      return ready(KEY, { problem: SETTINGS_BROKEN });
    case 'moreChats':
      return ready(KEY, { chatLimit: { limit: 5, usual: MOCK_AGY_CHATS } });
    case 'unknown':
      return { provider: MOCK_AGY, setup: { kind: 'unknown' }, signIn: { kind: 'unknown' } };
  }
}
