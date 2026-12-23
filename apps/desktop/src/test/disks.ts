import { DaemonError, isApiError } from '@/ipc/errors';
import { createMockConnection } from '@/ipc/mock';
import type {
  ApiError,
  DiskFolderCheck,
  DiskLocations,
  DiskMoveStage,
  DiskTarget,
  InstanceId,
  InstanceView,
  MoveDisk,
} from '@/ipc/types';
import { sampleInstance } from './fixtures';

const GB = 1_000_000_000;

/** A sample account that is stopped with nothing open, so its sandbox can move. */
export function idleAccount(name: Parameters<typeof sampleInstance>[0]): InstanceView {
  const view = sampleInstance(name);
  return { ...view, status: { ...view.status, state: { kind: 'stopped' }, sessions: 0 } };
}

/** Where the sandboxes of `accounts` are when nobody chose a place: all in the data folder. */
export function sampleDiskLocations(
  accounts: readonly InstanceView[] = [],
  bytes = 10 * GB,
): DiskLocations {
  return {
    default: {
      path: '/Users/me/Library/Application Support/Claude Manager/vm',
      availableBytes: 312 * GB,
      accounts: accounts.map((view) => ({
        instance: view.instance.id,
        bytes,
        neededBytes: bytes + GB,
      })),
    },
    locations: [],
  };
}

/** A folder on the external disk 「T7」 that can hold sandboxes. */
export const T7_CHECK: DiskFolderCheck = {
  path: '/Volumes/T7/Claude Manager Linux',
  availableBytes: 410 * GB,
  fileSystem: 'APFS',
  isExternal: true,
  isEncrypted: true,
};

export interface DiskStub {
  locations: DiskLocations;
  /** The accounts, in place of the mock's own. */
  accounts?: InstanceView[];
  /** What `diskLocation.check` says; an error is a refusal. Read at each check. */
  check?: () => DiskFolderCheck | ApiError;
  /** What `instance.moveDisk` refuses, by account; its other requests always work. */
  refused?: Record<InstanceId, ApiError>;
  /** Why `instance.moveDisk.removeOld` leaves the files where they are; without one it works. */
  kept?: ApiError;
  /** Why `instance.moveDisk.keepOld` fails and they are still told of; without one it works. */
  told?: ApiError;
  /** How `instance.moveDisk.back` goes; without it, it works at once. */
  back?: () => Promise<void>;
}

/** `view` while its sandbox moves to 「T7」 and has come as far as `stage`. */
export function movingAccount(view: InstanceView, stage: DiskMoveStage): InstanceView {
  const to = '/Volumes/T7/Claude Manager Linux';
  const stages: DiskMoveStage[] = [
    'copying',
    'verifying',
    'switching',
    'confirming',
    'removingOld',
  ];
  return { ...view, status: { ...view.status, state: { kind: 'moving', to, stage, stages } } };
}

/**
 * A quiet mock whose `diskLocation.*` and `instance.moveDisk` answer from `stub`, with every one
 * of those requests kept in `asked`.
 */
export function stubDisks(stub: DiskStub) {
  const { locations, accounts, check, refused = {}, kept, told, back } = stub;
  const connection = createMockConnection({ live: false, latency: 0 });
  const { client } = connection;
  const asked: { method: string; params: unknown }[] = [];
  let current = locations;

  const setDefault = (to: DiskTarget): DiskLocations => {
    const { newAccounts: _before, ...rest } = current;
    if (to.kind === 'default') return rest;
    if (to.kind === 'location') return { ...rest, newAccounts: to.id };
    const found = check?.();
    if (!found || isApiError(found)) throw new Error('the folder was never accepted');
    const { path, availableBytes } = found;
    return {
      ...rest,
      locations: [...rest.locations, { id: 'place-new', path, availableBytes, accounts: [] }],
      newAccounts: 'place-new',
    };
  };

  const call = client.call.bind(client);
  client.call = (async (method: string, params: unknown) => {
    if (method === 'instance.list' && accounts) return structuredClone(accounts);
    if (method.startsWith('diskLocation.') || method.startsWith('instance.moveDisk')) {
      asked.push({ method, params });
    }
    switch (method) {
      case 'diskLocation.list':
        return structuredClone(current);
      case 'diskLocation.check': {
        const found = check?.();
        if (!found) throw new Error('no answer prepared for diskLocation.check');
        if (isApiError(found)) throw new DaemonError(found);
        return structuredClone(found);
      }
      case 'diskLocation.setDefault':
        current = setDefault((params as { to: DiskTarget }).to);
        return structuredClone(current);
      case 'instance.moveDisk': {
        const refusal = refused[(params as MoveDisk).instance];
        if (refusal) throw new DaemonError(refusal);
        return null;
      }
      case 'instance.moveDisk.removeOld':
        if (kept) throw new DaemonError(kept);
        return null;
      case 'instance.moveDisk.keepOld':
        if (told) throw new DaemonError(told);
        return null;
      case 'instance.moveDisk.back':
        await back?.();
        return null;
      case 'instance.moveDisk.cancel':
        return null;
      default:
        return call(method as never, params as never);
    }
  }) as typeof client.call;

  if (accounts) {
    const subscribe = client.subscribe.bind(client);
    client.subscribe = (listener) =>
      subscribe((event) =>
        listener(
          event.event === 'snapshot'
            ? { ...event, data: { ...event.data, instances: structuredClone(accounts) } }
            : event,
        ),
      );
  }

  return {
    connection,
    asked,
    /** What was asked of one method, in order. */
    paramsOf: (method: string) =>
      asked.filter((request) => request.method === method).map((request) => request.params),
  };
}
