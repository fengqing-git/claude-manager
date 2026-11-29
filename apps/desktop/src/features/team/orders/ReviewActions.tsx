import { ClipboardCheck, Undo2, UserRoundCog } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import type { TeamJob } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { TextArea } from '@/ui/TextArea';
import { submitOnCommandReturn } from './commandReturn';
import { isReassignable } from './orderModel';
import { useTaskChange } from './orderMutations';
import { taskName } from './taskTitle';

type Asking = 'accept' | 'sendBack' | 'reassign' | null;

/** One thing a task's details offer, placed by importance: a button, or an item behind ⋯. */
export interface ActionSpec {
  id: string;
  label: string;
  icon: ReactNode;
  onPress: () => void;
  tooltip?: string;
  isPending?: boolean;
  isDisabled?: boolean;
  isExpanded?: boolean;
}

/**
 * What the person can decide about a task's review themselves, beside the main account doing
 * it: accept it, or send it back to the same worker with feedback. A task that waits, paused or
 * failed can go to someone else, who goes on in its worktree and branch with its conversation.
 */
export function useReviewActions(job: TeamJob): {
  accept: ActionSpec | null;
  sendBack: ActionSpec | null;
  reassign: ActionSpec | null;
  dialogs: ReactNode;
} {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const [asking, setAsking] = useState<Asking>(null);
  const [text, setText] = useState('');
  const [isChecked, setIsChecked] = useState(false);
  const options = {
    onError: (error: Error) => showError(error),
    onSuccess: () => setAsking(null),
  };
  const accept = useTaskChange('team.accept', options);
  const sendBack = useTaskChange('team.sendBack', options);
  const reassign = useTaskChange('team.reassign', options);
  const task = taskName(t, job.title);
  const ask = (next: Asking) => {
    setText('');
    setIsChecked(false);
    setAsking(next);
  };
  const isReview = job.state === 'review';
  const canReassign = isReassignable(job);
  const close = (isOpen: boolean) => {
    if (!isOpen) setAsking(null);
  };
  const doAccept = () =>
    accept.mutate({ job: job.id, ...(text.trim() ? { note: text.trim() } : {}) });
  const doSendBack = () => {
    setIsChecked(true);
    if (text.trim()) sendBack.mutate({ job: job.id, feedback: text.trim() });
  };
  const dialogs = (
    <>
      <AlertDialog
        isOpen={asking === 'accept'}
        onOpenChange={close}
        tone="review"
        icon={<ClipboardCheck aria-hidden="true" />}
        title={t('teamOrders.review.acceptTitle', { task })}
        actions={(dismiss) => (
          <>
            <Button onPress={dismiss}>{t('common.cancel')}</Button>
            <Button variant="primary" isPending={accept.isPending} onPress={doAccept}>
              {t('teamOrders.review.accept')}
            </Button>
          </>
        )}
      >
        <p>{t('teamOrders.review.acceptBody')}</p>
        <TextArea
          label={t('teamOrders.review.acceptNote')}
          rows={2}
          value={text}
          onChange={setText}
          onKeyDown={submitOnCommandReturn(doAccept, accept.isPending)}
        />
      </AlertDialog>
      <AlertDialog
        isOpen={asking === 'sendBack'}
        onOpenChange={close}
        icon={<Undo2 aria-hidden="true" />}
        title={t('teamOrders.review.sendBackTitle', { task })}
        actions={(dismiss) => (
          <>
            <Button onPress={dismiss}>{t('common.cancel')}</Button>
            <Button variant="primary" isPending={sendBack.isPending} onPress={doSendBack}>
              {t('teamOrders.review.send')}
            </Button>
          </>
        )}
      >
        <p>{t('teamOrders.review.sendBackBody', { name: job.helperName })}</p>
        <TextArea
          label={t('teamOrders.review.feedback')}
          placeholder={t('teamOrders.review.feedbackPlaceholder')}
          rows={5}
          value={text}
          onChange={setText}
          onKeyDown={submitOnCommandReturn(doSendBack, sendBack.isPending)}
          autoFocus
          errorMessage={
            isChecked && !text.trim() ? t('teamOrders.review.feedbackRequired') : undefined
          }
        />
      </AlertDialog>
      <AlertDialog
        isOpen={asking === 'reassign'}
        onOpenChange={close}
        icon={<UserRoundCog aria-hidden="true" />}
        title={t('teamOrders.review.reassignTitle', { task })}
        actions={(dismiss) => (
          <>
            <Button onPress={dismiss} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button
              variant="primary"
              isPending={reassign.isPending}
              onPress={() => reassign.mutate({ job: job.id })}
            >
              {t('teamOrders.review.reassignConfirm')}
            </Button>
          </>
        )}
      >
        <p>
          {job.cleaned
            ? t('teamOrders.review.reassignBodyCleaned', { name: job.helperName })
            : t('teamOrders.review.reassignBody', { name: job.helperName })}
        </p>
      </AlertDialog>
    </>
  );
  return {
    accept: isReview
      ? {
          id: 'accept',
          label: t('teamOrders.review.accept'),
          icon: <ClipboardCheck />,
          onPress: () => ask('accept'),
        }
      : null,
    sendBack: isReview
      ? {
          id: 'sendBack',
          label: t('teamOrders.review.sendBack'),
          icon: <Undo2 />,
          onPress: () => ask('sendBack'),
        }
      : null,
    reassign: canReassign
      ? {
          id: 'reassign',
          label: t('teamOrders.review.reassign'),
          icon: <UserRoundCog />,
          onPress: () => ask('reassign'),
        }
      : null,
    dialogs,
  };
}
