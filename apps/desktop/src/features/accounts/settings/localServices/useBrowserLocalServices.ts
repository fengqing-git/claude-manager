import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { openAccountBrowser } from '@/ipc/browser';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';
import type { BrowserLocalService, BrowserLocalServiceTarget, InstanceId } from '@/ipc/types';

type Change = { target: BrowserLocalServiceTarget; port: number } & (
  | { kind: 'set'; enabled: boolean }
  | { kind: 'remove' }
);

export function useBrowserLocalServices(instance: InstanceId) {
  const client = useDaemon();
  const queries = useQueryClient();
  const key = queryKeys.browserLocalServices(instance);
  const rules = useQuery({
    queryKey: key,
    queryFn: async () => {
      const result = await client.call('browser.localServices.list', { instance });
      if (result.some((rule) => rule.instanceId !== instance)) {
        throw new Error('Local service permissions belong to another account');
      }
      return result;
    },
    staleTime: 0,
    refetchInterval: 2000,
    retry: false,
  });
  const change = useMutation({
    mutationFn: async (input: Change) => {
      const params = { instance, target: input.target, port: input.port };
      if (input.kind === 'remove') {
        await client.call('browser.localServices.remove', params);
      } else {
        const result = await client.call('browser.localServices.set', {
          ...params,
          enabled: input.enabled,
        });
        if (result.instanceId !== instance) {
          throw new Error('Local service permission belongs to another account');
        }
      }
    },
    onSettled: () => queries.invalidateQueries({ queryKey: key }),
  });
  const open = useMutation({
    mutationFn: (rule: BrowserLocalService) => {
      if (rule.instanceId !== instance || !rule.enabled) {
        throw new Error('An enabled permission for this account is required');
      }
      return openAccountBrowser(client, queries, instance, rule.url);
    },
  });
  return { rules, change, open };
}
