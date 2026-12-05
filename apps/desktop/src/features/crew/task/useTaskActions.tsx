import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { mergeNote } from '@/features/claudeChat/crew/mergeNote';
import { useDaemonMutation } from '@/ipc/mutations';
import type { CrewClosedHow, CrewMerge, CrewTask } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { announce } from '@/ui/LiveRegion';
import { showToast } from '@/ui/Toast';
import { putTask, useMergeTasks, useTaskChange } from '../crewMutations';
import { useRefusal } from '../useRefusal';

/** A merge that did not go in: the files in its way, or why it was turned down. */
export type MergeProblem = Pick<CrewMerge, 'result' | 'files' | 'reason'>;

/** What the person can do to a task, each said back once it is done. */
export function useTaskActions(task: CrewTask) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const refuse = useRefusal();
  const onError = (error: Error) => refuse(error);
  const [problem, setProblem] = useState<MergeProblem | null>(null);
  // Another try, or the task going on, leaves the last refusal behind.
  const [problemAt, setProblemAt] = useState(task.state);
  if (problem && problemAt !== task.state) {
    setProblem(null);
    setProblemAt(task.state);
  }
  const stopping = useTaskChange('crew.stopTask');
  const closing = useTaskChange('crew.closeTask');
  // On the mutation itself: the view may be gone by the time the new member takes it up.
  const moving = useDaemonMutation('crew.moveTask', {
    onSuccess(moved) {
      putTask(queryClient, moved);
      const said = t('crew.task.moved', { member: spacedName(moved.memberName) });
      showToast({ title: tightenPunctuation(said) });
    },
    onError,
  });
  const isShown = useRef(true);
  useEffect(() => {
    isShown.current = true;
    return () => {
      isShown.current = false;
    };
  }, []);
  // On the mutation itself: a merge may answer after the person moved on to another task.
  const merging = useMergeTasks({
    onMerged([merge]) {
      if (!merge) return;
      const { title } = merge.task;
      if (merge.result === 'handed_in') {
        showToast({ title: t('crewTask.handIn.sent', { title }), tone: 'success' });
        return;
      }
      if (merge.result === 'merged' || merge.result === 'nothing') {
        showToast({
          title: t(merge.result === 'merged' ? 'crew.merge.merged' : 'crew.merge.accepted', {
            title,
          }),
          ...(merge.reason ? { description: mergeNote(merge.reason, t) } : {}),
          tone: 'success',
        });
        return;
      }
      const words = t(merge.result === 'conflict' ? 'crew.merge.conflict' : 'crew.merge.refused');
      if (!isShown.current) {
        showToast({ title: words, description: title, tone: 'warn' });
        return;
      }
      setProblemAt(merge.task.state);
      setProblem(merge);
      announce(words);
    },
    onError,
  });
  const sending = useDaemonMutation('crew.send', {
    onSuccess: (sent) => putTask(queryClient, sent.task),
    onError,
  });
  return {
    problem,
    isStopping: stopping.isPending,
    isGoingOn: sending.isPending,
    isMerging: merging.isPending,
    stop: () => stopping.mutate({ task: task.id }, { onError }),
    goOn: () => sending.mutate({ task: task.id, text: t('crew.task.goOnMessage') }),
    merge: () => {
      setProblem(null);
      merging.mutate({ tasks: [task.id] });
    },
    close: (how: CrewClosedHow, keepWorktree = false) =>
      closing.mutate(
        { task: task.id, how, ...(keepWorktree ? { keepWorktree } : {}) },
        { onError },
      ),
    move: (member: string) => moving.mutate({ task: task.id, member }),
  };
}

export type TaskActions = ReturnType<typeof useTaskActions>;
