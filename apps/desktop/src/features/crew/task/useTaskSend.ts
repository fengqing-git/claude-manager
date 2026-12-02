import { useMutation, useQueryClient } from '@tanstack/react-query';
import { forgetDraft, readDraft } from '@/features/claudeChat/draft/draftStore';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { CrewSent, CrewTask } from '@/ipc/types';
import { putTask } from '../crewMutations';
import { toBase64 } from './steerImages';

/**
 * A task's draft lives in the chat's draft store under a key of its own, so it outlives the view
 * and switching tasks: the store already keeps the photos and releases their previews.
 */
export function taskDraftKey(task: string): string {
  return `crew-task:${task}`;
}

export interface SendRequest {
  task: CrewTask;
  interrupt: boolean;
}

/**
 * Sends a task's draft: each photo goes up on its own first (one frame holds one), then the
 * message names them. The draft clears only once the daemon took it; a failure keeps it and says
 * why. The task rides along with the request, so a switch meanwhile clears the right draft.
 */
export function useTaskSend() {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  return useMutation<CrewSent, Error, SendRequest>({
    mutationFn: async ({ task, interrupt }) => {
      const draft = readDraft(taskDraftKey(task.id));
      const images: string[] = [];
      for (const image of draft.images) {
        const data = await toBase64(image.file);
        images.push((await client.call('crew.addImage', { job: task.id, data })).id);
      }
      return client.call('crew.send', {
        task: task.id,
        text: draft.text.trim(),
        ...(images.length > 0 ? { images } : {}),
        ...(interrupt ? { interrupt } : {}),
      });
    },
    onSuccess: (sent, { task }) => {
      forgetDraft(taskDraftKey(task.id));
      putTask(queryClient, sent.task);
    },
    onError: (error) => showError(error),
  });
}
