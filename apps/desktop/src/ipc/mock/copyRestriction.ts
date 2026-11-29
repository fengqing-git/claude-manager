import { apiError } from '../errors';
import type { ApiError, InstanceStatus } from '../types';
import type { MockInstance } from './fixtures';
import type { Lifecycle } from './lifecycle';
import type { MockRuntime } from './runtime';

/**
 * Where the daemon refuses an account copy that holds a company seat this user may not copy:
 * once the password opens its manifest, at the import itself, or nowhere.
 */
export type MockSeatArchive = 'inspect' | 'import' | null;

export function copyRestricted(message: string): ApiError {
  return apiError('account_copy_restricted', message);
}

/** The daemon won't export such a seat, nor an imported copy of one. */
export function isExportRestricted(status: InstanceStatus): boolean {
  return status.copyRestricted === true || status.copyBlocked === true;
}

/** Why an imported copy of such a seat doesn't start here, or null when it may. */
export function copyRefusal(entry: MockInstance): ApiError | null {
  return entry.status.copyBlocked === true
    ? copyRestricted('this account is a copy of a company seat that may not be used here')
    : null;
}

/** The account's Linux signs in to such a seat (or no longer does): no export from now on. */
export function restrictCopies(runtime: MockRuntime, entry: MockInstance, isOn: boolean): void {
  runtime.setStatus(entry, {
    copyRestricted: isOn ? true : undefined,
    ...(isOn ? {} : { copyBlocked: undefined }),
  });
}

/**
 * An old copy finds out at its boot that it holds such a seat: the daemon stops it with the
 * notice that says why, and it stays stopped. With `isOn` false, the company allowed it after
 * all.
 */
export function blockCopy(
  runtime: MockRuntime,
  lifecycle: Lifecycle,
  entry: MockInstance,
  isOn: boolean,
): void {
  if (!isOn) {
    restrictCopies(runtime, entry, false);
    return;
  }
  const kind = entry.status.state.kind;
  runtime.setStatus(entry, { copyRestricted: true, copyBlocked: true });
  if (kind === 'stopped' || kind === 'failed') return;
  runtime.emit({
    event: 'notice',
    data: {
      code: 'access_ended',
      instance: entry.instance.id,
      params: { reason: 'account_copy_restricted' },
    },
  });
  void lifecycle.stop(entry, true);
}
