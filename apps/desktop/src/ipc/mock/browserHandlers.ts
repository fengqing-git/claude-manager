import { isWithin } from '@/lib/paths';
import type { Methods } from '../methods';
import { disksOf } from './disks';
import type { MockRuntime } from './runtime';
import { retriedSignIn } from './signIns';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

export function browserHandlers(runtime: MockRuntime) {
  const status: Handler<'browser.status'> = ({ instance }) =>
    runtime.browserStatus(runtime.findInstance(instance).instance.id);
  const open: Handler<'browser.open'> = ({ instance, url }) => {
    const entry = runtime.findInstance(instance);
    const id = entry.instance.id;
    if (entry.status.state.kind === 'deleting')
      runtime.fail('busy', 'the account is being deleted');
    disksOf(runtime).refuseUse(entry);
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
      if (retriedSignIn(runtime, id, url)) return runtime.browserStatus(id);
    }
    // The page goes to Google Chrome inside the account's Linux, and the daemon says `stopped`.
    runtime.showChrome(id);
    return runtime.browserStatus(id);
  };
  const openFile: Handler<'browser.openFile'> = ({ instance, path }) => {
    const entry = runtime.findInstance(instance);
    const id = entry.instance.id;
    disksOf(runtime).refuseUse(entry);
    const isSeen = runtime.state.folders.some(
      (folder) => folder.instances.includes(id) && isWithin(path, folder.path),
    );
    if (!isSeen) runtime.fail('invalid_request', 'not a file in a folder this account sees');
    runtime.showChrome(id);
    return runtime.browserStatus(id);
  };
  const close: Handler<'browser.close'> = ({ instance }) =>
    runtime.browserStatus(runtime.findInstance(instance).instance.id);
  return {
    'browser.open': open,
    'browser.openFile': openFile,
    'browser.close': close,
    'browser.status': status,
  };
}
