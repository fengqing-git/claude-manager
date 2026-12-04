import { CLAUDE_EXTENSION_URL } from '../browser';
import type { Methods } from '../methods';
import type { BrowserStatus } from '../types';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

export function browserHandlers(runtime: MockRuntime) {
  const tickets = new Map<string, number>();
  const status: Handler<'browser.status'> = ({ instance }) =>
    runtime.browserStatus(runtime.findInstance(instance).instance.id);
  const open: Handler<'browser.open'> = async ({ instance, url }) => {
    const entry = runtime.findInstance(instance);
    const id = entry.instance.id;
    if (entry.status.state.kind === 'deleting')
      runtime.fail('busy', 'the account is being deleted');
    if (url != null) {
      let valid = false;
      try {
        const parsed = new URL(url);
        valid =
          url.length <= 8192 &&
          [...url].every(
            (character) => character.charCodeAt(0) > 32 && character.charCodeAt(0) !== 127,
          ) &&
          ['https:', 'http:'].includes(parsed.protocol) &&
          !parsed.username &&
          !parsed.password;
      } catch {
        /* Invalid URLs are rejected without echoing their contents. */
      }
      if (!valid) runtime.fail('invalid_request', 'invalid browser URL');
    }
    // The page goes to Google Chrome inside the account's Linux; the account browser on this
    // computer never starts, and the daemon says `stopped` of it.
    if (runtime.isGuestBrowserActive()) {
      runtime.showChrome(id);
      return { ...runtime.browserStatus(id), state: 'stopped', unavailable: null, error: null };
    }
    // Once the store page shows, the person adds the extension there, as the mock plays it.
    const shown = (status: BrowserStatus) => {
      if (url === CLAUDE_EXTENSION_URL && status.state === 'running') {
        runtime.state.claudeExtensions.add(id);
      }
      return status;
    };
    const current = runtime.browserStatus(id);
    if (['running', 'starting', 'stopping'].includes(current.state)) return shown(current);
    const blocked: BrowserStatus = {
      ...current,
      state: 'blocked',
      unavailable: !entry.instance.proxyId ? 'proxyUnavailable' : 'coreMissing',
      error: null,
    };
    if (!entry.instance.proxyId || !runtime.options.browserTestMode)
      return runtime.setBrowser(blocked);
    const ticket = (tickets.get(id) ?? 0) + 1;
    tickets.set(id, ticket);
    runtime.setBrowser({ ...current, state: 'starting', unavailable: null, error: null });
    await runtime.sleep(0);
    if (tickets.get(id) !== ticket || runtime.browserStatus(id).state !== 'starting') {
      return runtime.browserStatus(id);
    }
    return shown(
      runtime.setBrowser({ ...current, state: 'running', unavailable: null, error: null }),
    );
  };
  const close: Handler<'browser.close'> = async ({ instance }) => {
    const id = runtime.findInstance(instance).instance.id;
    tickets.set(id, (tickets.get(id) ?? 0) + 1);
    const current = runtime.browserStatus(id);
    if (current.state === 'running' || current.state === 'starting') {
      runtime.setBrowser({ ...current, state: 'stopping' });
      await runtime.sleep(0);
    }
    return runtime.stopBrowser(id);
  };
  return { 'browser.open': open, 'browser.close': close, 'browser.status': status };
}
