import { ArrowUp } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { accountOf } from '@/features/team/collaborator';
import { useTeamJobAction } from '@/ipc/mutations';
import type { TeamJob } from '@/ipc/types';
import { ChatButton } from '../kit/ChatButton';
import { ICON_SM } from '../kit/icons';
import { isComposing } from '../kit/isComposing';
import styles from './ReplyComposer.module.css';

const MAX_REPLY_CHARS = 32 * 1024;

/**
 * A few words back to the helper, under the card: it carries on in the same conversation and
 * branch. Return sends, Shift+Return starts a new line, Esc puts it away.
 */
export function ReplyComposer({
  job,
  helperName,
  onDone,
}: {
  job: TeamJob;
  helperName: string;
  onDone: () => void;
}) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const field = useRef<HTMLTextAreaElement>(null);
  const hint = useId();
  const [text, setText] = useState('');
  const reply = useTeamJobAction('team.reply', {
    onSuccess: onDone,
    onError: (error) => showError(error, { instanceId: accountOf(job) }),
  });
  const message = text.trim();
  const send = () => {
    if (message && !reply.isPending) reply.mutate({ job: job.id, message });
  };

  useEffect(() => {
    field.current?.focus({ preventScroll: true });
  }, []);

  return (
    <div className={styles.composer}>
      <textarea
        ref={field}
        className={styles.field}
        rows={2}
        maxLength={MAX_REPLY_CHARS}
        value={text}
        aria-label={t('team.next.replyLabel', { helper: helperName })}
        aria-describedby={hint}
        placeholder={t('team.next.replyPlaceholder', { helper: helperName })}
        onChange={(event) => setText(event.target.value)}
        onKeyDown={(event) => {
          if (isComposing(event)) return;
          if (event.key === 'Escape') {
            event.preventDefault();
            onDone();
          } else if (event.key === 'Enter' && !event.shiftKey) {
            event.preventDefault();
            send();
          }
        }}
      />
      <div className={styles.footer}>
        <span id={hint} className={styles.hint}>
          {t('team.next.replyHint', { helper: helperName })}
        </span>
        <ChatButton variant="ghost" onPress={onDone}>
          {t('common.cancel')}
        </ChatButton>
        <ChatButton
          variant="primary"
          isDisabled={!message}
          isPending={reply.isPending}
          onPress={send}
        >
          <ArrowUp {...ICON_SM} />
          {t('team.next.send')}
        </ChatButton>
      </div>
    </div>
  );
}
