import { useQuery } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';

/** Reports the accounts' Claude sent by itself, newest first; new ones arrive as events. */
export function useClaudeReports() {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.claudeFeedback,
    queryFn: () => client.call('feedback.claudeList', null),
  });
}

/** Exactly what one of them sent; a kept copy never changes. */
export function useClaudeReport(id: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: queryKeys.claudeFeedbackReport(id),
    queryFn: () => client.call('feedback.claudeGet', { id }),
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  });
}
