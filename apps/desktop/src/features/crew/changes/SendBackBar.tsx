import { useQueryClient } from '@tanstack/react-query';
import { Undo2 } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { isComposing } from '@/features/claudeChat/kit/isComposing';
import { useDaemonMutation } from '@/ipc/mutations';
import type { CrewDiffFile, CrewTask } from '@/ipc/types';
import { spacedName, tightenPunctuation } from '@/lib/quotes';
import { showToast } from '@/ui/Toast';
import { putTask } from '../crewMutations';
import { isHandInPending } from '../model/handIn';
import { MAX_MESSAGE_BYTES, utf8Length } from '../task/steerImages';
import { TalkButton } from '../ui/TalkButton';
import { useRefusal } from '../useRefusal';
import { orderedComments, sendBackMessage } from './changesModel';
import { clearSent, closeChanges, setSendNote, useTaskChanges } from './changesStore';
import styles from './SendBackBar.module.css';

/** The comments written so far, and a word on the whole, going back as one message. */
export function SendBackBar({ task, files }: { task: CrewTask; files: readonly CrewDiffFile[] }) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const refuse = useRefusal();
  const hintId = useId();
  const { comments, note } = useTaskChanges(task.id);
  const ordered = orderedComments(comments, files);
  const message = sendBackMessage(t, ordered, note);
  const count = ordered.length;
  const name = spacedName(task.memberName);
  const isHeld = isHandInPending(task);
  const isTooLong = utf8Length(message) > MAX_MESSAGE_BYTES;
  const isEmpty = count === 0 && note.trim() === '';
  // On the mutation itself: the answer may come after the view is gone.
  const sending = useDaemonMutation('crew.send', {
    onSuccess(sent) {
      putTask(queryClient, sent.task);
      if (sent.state === 'failed') {
        showToast({ title: t('crew.receipt.failed'), tone: 'warn' });
        return;
      }
      clearSent(task.id);
      closeChanges(task.id);
      showToast({
        title: t('crewTask.changes.sentToast', { name }),
        description: tightenPunctuation(t(`crew.receipt.${sent.when}`, { name })),
        tone: 'success',
      });
    },
    onError: refuse,
  });
  const hint = isHeld
    ? t('crewTask.changes.held')
    : isTooLong
      ? t('crewTask.changes.tooLong')
      : count > 0
        ? t('crewTask.changes.pending', { count, name })
        : t('crewTask.changes.hint', { name });
  const send = () => {
    if (isHeld || isTooLong || isEmpty || sending.isPending) return;
    sending.mutate({ task: task.id, text: message });
  };
  return (
    <div className={styles.bar}>
      <p id={hintId} className={styles.hint} data-warn={isHeld || isTooLong || undefined}>
        {tightenPunctuation(hint)}
      </p>
      <input
        className={styles.note}
        type="text"
        value={note}
        placeholder={t('crewTask.changes.overall')}
        aria-label={t('crewTask.changes.overall')}
        aria-describedby={hintId}
        onChange={(event) => setSendNote(task.id, event.target.value)}
        onKeyDown={(event) => {
          if (event.key !== 'Enter' || isComposing(event)) return;
          event.preventDefault();
          send();
        }}
      />
      <TalkButton
        variant="primary"
        icon={<Undo2 size={14} strokeWidth={2} aria-hidden="true" />}
        isDisabled={isHeld || isTooLong || isEmpty}
        isPending={sending.isPending}
        onPress={send}
      >
        {t('crewTask.changes.sendBack', { count })}
      </TalkButton>
    </div>
  );
}
