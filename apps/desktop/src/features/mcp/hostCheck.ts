import type { HostCheckProblem, HostControlStatus } from '@/ipc/types';

/**
 * Why the permissions are unknown: the daemon's reason, `host.status` itself failing, or a
 * background service that outlived the login it started in and needs a restart.
 */
export type CheckFailure = HostCheckProblem | 'unanswered' | 'sessionLost';

export type PermissionState = 'allowed' | 'notAllowed' | 'checking' | 'failed';

/**
 * Why checking the permissions does not work right now, or null while it does or has not
 * answered yet. The daemon reports a reason only once a failure repeats.
 */
export function checkFailure(
  status: HostControlStatus | undefined,
  hasQueryFailed: boolean,
): CheckFailure | null {
  if (status?.isGuiSessionLost) return 'sessionLost';
  if (status?.checkProblem) return status.checkProblem;
  return hasQueryFailed ? 'unanswered' : null;
}

/** A known answer stays shown while a later `host.status` fails; "checking" is only the wait. */
export function permissionState(
  isGranted: boolean | null | undefined,
  failure: CheckFailure | null,
): PermissionState {
  if (isGranted === true) return 'allowed';
  if (isGranted === false) return 'notAllowed';
  return failure ? 'failed' : 'checking';
}
