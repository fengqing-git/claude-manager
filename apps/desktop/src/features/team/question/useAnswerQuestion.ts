import { useQueryClient } from '@tanstack/react-query';
import { upsertJob } from '@/ipc/events';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamJob } from '@/ipc/types';
import { rememberAnswer } from './answered';

/** Most an answer may say, in bytes, as the daemon takes it. */
export const MAX_ANSWER_BYTES = 16 * 1024;

const encoder = new TextEncoder();

/** Whether an answer fits what the daemon takes. */
export const fitsAnswer = (text: string): boolean =>
  encoder.encode(text).length <= MAX_ANSWER_BYTES;

/**
 * Answers a worker's question (`team.answer`); a chosen option goes as its text. The daemon
 * may take up to a minute and a half while the worker's run stops, so callers show it pending
 * and send once. The task, as it answers, replaces it in the list at once, and the answer is
 * kept to be shown where the question was.
 */
export function useAnswerQuestion(options: { onSuccess?: () => void } = {}) {
  const queryClient = useQueryClient();
  return useDaemonMutation('team.answer', {
    onSuccess(job, { job: id, question, answer }) {
      rememberAnswer(id, { question, text: answer });
      queryClient.setQueryData<TeamJob[]>(
        queryKeys.teamJobs,
        (list) => list && upsertJob(list, job),
      );
      options.onSuccess?.();
    },
  });
}
