import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceId, SshAccess } from '@/ipc/types';

/**
 * Which accounts this computer's `ssh` may reach. The daemon sends no event for it, and an
 * account starting or stopping changes the answer, so the list is read again whenever asked.
 */
export function useSshAccess(revision: string) {
  const client = useDaemon();
  const queries = useQueryClient();
  const list = useQuery({
    queryKey: [...queryKeys.sshAccess, revision],
    queryFn: () => client.call('ssh.list', null),
    staleTime: 0,
    placeholderData: (previous) => previous,
  });

  const store = (changed: SshAccess) =>
    queries.setQueriesData<SshAccess[]>({ queryKey: queryKeys.sshAccess }, (current) =>
      current?.map((entry) => (entry.instanceId === changed.instanceId ? changed : entry)),
    );

  const setEnabled = useMutation({
    mutationFn: ({ instance, enabled }: { instance: InstanceId; enabled: boolean }) =>
      client.call(enabled ? 'ssh.enable' : 'ssh.disable', { instance }),
    onSuccess: store,
  });

  const test = useMutation({
    mutationFn: (instance: InstanceId) => client.call('ssh.test', { instance }),
  });

  return { list, setEnabled, test };
}
