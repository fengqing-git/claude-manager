import { useMutation, useQueryClient } from '@tanstack/react-query';
import { forgetDraft, readDraft } from '@/features/claudeChat/draft/draftStore';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { accountOf } from '@/features/team/collaborator';
import { useDaemon } from '@/ipc/DaemonProvider';
import { upsertJob } from '@/ipc/events';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamJob, TeamSteered, TeamSteerWhen } from '@/ipc/types';
import { toBase64 } from './steerImages';

/**
 * A task's draft lives in the chat's draft store under a key of its own, so it outlives the
 * view and switching tasks: the store already keeps the photos and releases their previews.
 */
export function steerDraftKey(job: string): string {
  return `team-steer:${job}`;
}

/** A deleted task's draft goes, its photos' previews with it. */
export function forgetSteerDraft(job: string): void {
  forgetDraft(steerDraftKey(job));
}

export interface SteerRequest {
  job: TeamJob;
  when: TeamSteerWhen;
}

/**
 * Sends a task's draft: each photo goes up on its own first (one frame holds one), then the
 * message names them. The draft clears only once the daemon took it; a failure keeps it and
 * says why, as the task's other actions do. The task rides along with the request, so a
 * switch to another task meanwhile clears the right draft.
 */
export function useSteerSend() {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  return useMutation<TeamSteered, Error, SteerRequest>({
    mutationFn: async ({ job, when }) => {
      const draft = readDraft(steerDraftKey(job.id));
      const images: string[] = [];
      for (const image of draft.images) {
        const data = await toBase64(image.file);
        images.push((await client.call('team.addImage', { job: job.id, data })).id);
      }
      return client.call('team.steer', { job: job.id, message: draft.text.trim(), images, when });
    },
    onSuccess: (result, { job }) => {
      queryClient.setQueryData<TeamJob[]>(
        queryKeys.teamJobs,
        (list) => list && upsertJob(list, result.job),
      );
      forgetDraft(steerDraftKey(job.id));
    },
    onError: (error, { job }) => showError(error, { instanceId: accountOf(job) }),
  });
}
