// The mock daemon as either side of the check lists' line: an older one that knows only the single
// check command, or one that keeps lists. For `openTeamFile`'s `prepare`.
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName, ParamsOf, ResultOf } from '@/ipc/methods';
import type { MockConnection } from '@/ipc/mock';
import type { TeamsProject } from '@/ipc/types';

type Call = <M extends MethodName>(method: M, params: ParamsOf<M>) => Promise<ResultOf<M>>;

function wrap(
  connection: MockConnection,
  answer: (method: MethodName, params: unknown, original: Call) => Promise<unknown> | undefined,
): void {
  const original: Call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: MethodName, params: never) =>
    (await answer(method, params, original)) ?? original(method, params)) as Call;
}

function withoutList(project: TeamsProject): TeamsProject {
  const { checks: _, ...rest } = project;
  return rest;
}

/**
 * A daemon from before the lists: no `teams.integrations`, projects without `checks`, and
 * `teams.setProject` refusing them.
 */
export function asOldDaemon(connection: MockConnection): void {
  wrap(connection, (method, params, original) => {
    if (method === 'teams.integrations') {
      return Promise.reject(
        new DaemonError(apiError('invalid_request', `unknown method ${method}`)),
      );
    }
    if (method === 'teams.projects') {
      return original('teams.projects', params as ParamsOf<'teams.projects'>).then((list) =>
        list.map(withoutList),
      );
    }
    if (method === 'teams.setProject') {
      if ((params as ParamsOf<'teams.setProject'>).checks !== undefined) {
        return Promise.reject(new DaemonError(apiError('invalid_request', 'unknown field checks')));
      }
      return original('teams.setProject', params as ParamsOf<'teams.setProject'>).then(withoutList);
    }
    return undefined;
  });
}

/** A daemon that keeps lists: it answers `teams.integrations`, with none yet. */
export function asListDaemon(connection: MockConnection): void {
  wrap(connection, (method) => (method === 'teams.integrations' ? Promise.resolve([]) : undefined));
}
