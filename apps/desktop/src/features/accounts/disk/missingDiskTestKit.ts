import { vi } from 'vitest';
import type { MockConnection } from '@/ipc/mock';
import type { DiskLocations, DiskMissing, DiskMissingCause, InstanceView } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';

export const T7 = '/Volumes/T7/Claude Manager Linux';

const LOCATION = 't7';

export function missingFor(cause: DiskMissingCause = 'notConnected', path = T7): DiskMissing {
  return { path, cause, since: '2026-10-14T09:41:00Z' };
}

/** Research (claude4), stopped, its sandbox on a disk that is missing. */
export function unplugged(missing = missingFor()): InstanceView {
  const view = sampleInstance('research');
  return {
    ...view,
    instance: { ...view.instance, diskLocation: LOCATION },
    status: { ...view.status, state: { kind: 'stopped' }, diskMissing: missing },
  };
}

/** `accounts` on T7 and the others in the default place. */
export function placesWith(
  missing: DiskMissing | undefined,
  accounts: readonly string[] = [ids.research],
): DiskLocations {
  const others = [ids.work, ids.personal, ids.clientA, ids.research].filter(
    (id) => !accounts.includes(id),
  );
  return {
    default: {
      path: '/Users/me/Library/Application Support/Claude Manager',
      accounts: others.map((instance) => ({ instance })),
    },
    locations: [
      { id: LOCATION, path: T7, accounts: accounts.map((instance) => ({ instance })), missing },
    ],
  };
}

/** Answers every `diskLocation.*` call with `answer`, and returns the spy that sees them. */
export function answerDisks(
  connection: MockConnection,
  answer: (method: string, params: unknown) => DiskLocations | Promise<DiskLocations>,
) {
  const asked = vi.fn(answer);
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) =>
    method.startsWith('diskLocation.')
      ? asked(method, params)
      : call(method as never, params as never)) as typeof connection.client.call;
  return asked;
}
