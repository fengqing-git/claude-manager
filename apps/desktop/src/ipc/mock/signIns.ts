// Sign-ins Claude Code asks for in a terminal of the preview: each page opens in the account's
// Chrome, and waits for it while Linux has none.
import { apiError } from '../errors';
import type { ApiError, LoginBrowser, LoginRequest } from '../types';
import type { MockRuntime } from './runtime';

/** A link like the ones the daemon sends, for the manual sign-in that shows a code. */
const SIGN_IN_LINK =
  'https://claude.ai/oauth/authorize?code=true&client_id=mock&redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback&state=mock';

export const CHROME_NOT_INSTALLED: ApiError = apiError(
  'desktop_install_failed',
  'downloading Google Chrome failed',
  { account: 'claude1', app: 'chrome', reason: 'download' },
);

/** About how long an installation takes in the preview. */
const INSTALL_MILLISECONDS = 5000;

/** `open` shows a page in the account's Chrome, as `browser.open` does. */
export function askToSignIn(
  runtime: MockRuntime,
  instance: string,
  open: (instance: string, url: string) => Promise<unknown>,
): void {
  const request = made(runtime, instance);
  runtime.state.logins.push(request);
  runtime.emit({ event: 'login.requested', data: request });
  // Handed to the account's Google Chrome, a page that returns to Claude Code by itself is
  // delivered; one with a code to paste, or one that could not open, stays.
  void open(instance, request.url)
    .then(() => delivered(runtime, request))
    .catch(() => undefined);
}

/** The same in a Linux without Chrome, whose first installation fails. */
export function askToSignInWithoutChrome(runtime: MockRuntime, instance: string): void {
  const request = made(runtime, instance);
  runtime.state.logins.push(request);
  wait(runtime, request, { kind: 'preparing' });
  runtime.schedule(INSTALL_MILLISECONDS, () =>
    wait(runtime, request, { kind: 'failed', error: CHROME_NOT_INSTALLED }),
  );
}

/** Tries the installation again for the page of a sign-in that waits for it; false for others. */
export function retriedSignIn(runtime: MockRuntime, instance: string, url: string): boolean {
  const request = runtime.state.logins.find(
    (each) => each.instance === instance && each.url === url && each.browser,
  );
  if (!request) return false;
  if (request.browser?.kind === 'failed') {
    wait(runtime, request, { kind: 'preparing' });
    runtime.schedule(INSTALL_MILLISECONDS, () => {
      wait(runtime, request, undefined);
      runtime.showChrome(instance);
      delivered(runtime, request);
    });
  }
  return true;
}

function made(runtime: MockRuntime, instance: string): LoginRequest {
  return {
    requestId: crypto.randomUUID(),
    instance,
    url: runtime.signInPage(SIGN_IN_LINK),
    createdAt: runtime.timestamp(),
  };
}

/** What the page waits for from now on; `undefined`: Chrome is there. */
function wait(runtime: MockRuntime, request: LoginRequest, browser: LoginBrowser | undefined) {
  if (browser) request.browser = browser;
  else delete request.browser;
  runtime.emit({ event: 'login.requested', data: structuredClone(request) });
}

function delivered(runtime: MockRuntime, { requestId, instance, url }: LoginRequest): void {
  if (url === SIGN_IN_LINK) return;
  const { state } = runtime;
  state.logins = state.logins.filter((pending) => pending.requestId !== requestId);
  runtime.emit({
    event: 'login.finished',
    data: { requestId, instance, outcome: 'dismissed' },
  });
}
