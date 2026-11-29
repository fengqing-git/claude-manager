import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { NewPortForward, UpdatePortForward } from '@/ipc/types';

export function usePortForwards() {
  const client = useDaemon();
  const queries = useQueryClient();
  const rules = useQuery({
    queryKey: ['ports'],
    queryFn: () => client.call('port.list', null),
    refetchInterval: 2000,
    staleTime: 0,
  });
  const interfaces = useQuery({
    queryKey: ['portInterfaces'],
    queryFn: () => client.call('port.interfaces', null),
    refetchInterval: 10_000,
    staleTime: 0,
  });
  const changed = () => void queries.invalidateQueries({ queryKey: ['ports'] });
  const add = useMutation({
    mutationFn: (params: NewPortForward) => client.call('port.add', params),
    onSuccess: changed,
  });
  const update = useMutation({
    mutationFn: (params: UpdatePortForward) => client.call('port.update', params),
    onSuccess: changed,
  });
  const remove = useMutation({
    mutationFn: (id: string) => client.call('port.remove', { id }),
    onSuccess: changed,
  });
  return { rules, interfaces, add, update, remove };
}
