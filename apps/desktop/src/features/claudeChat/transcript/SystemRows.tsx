import { ChevronDown, ChevronRight, CircleAlert, Info, SquareTerminal } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import styles from '../ChatTranscript.module.css';
import type { ChatItem } from '../chatModel';
import { useOpenOnFind } from '../find/findReveal';
import { ICON_SM } from '../kit/icons';
import { PLAN_FOLLOW_MODES } from '../plan/planFollowUp';
import { ResumedMark } from './ResumedMark';

const FOLDED_LINES = 3;

/** A quiet line of the view's own: a notice, or what a slash command said. */
export function SystemRow({
  itemId,
  children,
  isError,
  icon,
}: {
  itemId?: string;
  children: ReactNode;
  isError?: boolean;
  /** In place of the notice's own; a small icon (`ICON_SM`). */
  icon?: ReactNode;
}) {
  return (
    <div className={styles.system} data-item-id={itemId} data-error={isError || undefined}>
      {icon ?? (isError ? <CircleAlert {...ICON_SM} /> : <Info {...ICON_SM} />)}
      <div className={styles.systemText}>{children}</div>
    </div>
  );
}

/**
 * A card nobody answered in time: Claude Code asks it in the computer's terminal now, where only
 * the person answers it.
 */
export function ExpiredRow({ onShowTerminal }: { onShowTerminal?: () => void }) {
  const { t } = useTranslation();
  return (
    <SystemRow icon={<SquareTerminal {...ICON_SM} />}>
      <span>{t('chat.permissionExpired')}</span>
      {onShowTerminal && (
        <button type="button" className={styles.link} onClick={onShowTerminal}>
          {t('chat.showTerminal')}
        </button>
      )}
    </SystemRow>
  );
}

export function NoticeRow({
  item,
  onShowTerminal,
}: {
  item: Extract<ChatItem, { kind: 'notice' }>;
  onShowTerminal: () => void;
}) {
  const { t } = useTranslation();
  const plain = (text: string) => <SystemRow itemId={item.id}>{text}</SystemRow>;
  if (item.code === 'turn_stopped') return plain(t('chat.turnStopped'));
  if (item.code === 'history_partial') return plain(t('chat.history.resumePartial'));
  if (item.code === 'history_failed') return plain(t('chat.history.resumeFailed'));
  if (item.code === 'events_lost') return plain(t('chat.eventsLost'));
  if (item.code === 'replay_truncated') return plain(t('chat.host.truncated'));
  if (item.code === 'host_ended') return <ResumedMark item={item} />;
  if (item.code === 'model_reread') return plain(t('chat.model.reread', { name: item.detail }));
  if (item.code === 'effort_reread') return plain(t('chat.effort.reread', { name: item.detail }));
  if (item.code === 'plan_mode_failed') {
    const mode = PLAN_FOLLOW_MODES.find((entry) => entry === item.detail);
    return (
      <SystemRow itemId={item.id} isError>
        {t('chat.planApproval.modeFailed', { mode: mode ? t(`chat.mode.${mode}`) : item.detail })}
      </SystemRow>
    );
  }
  const title =
    item.code === 'turn_error'
      ? t('chat.turnError')
      : item.code === 'image_failed'
        ? t('chat.image.failed')
        : t('chat.submitFailed');
  // Why the terminal's box turned the message away, and what to do there; the words stay in
  // the composer for sending again.
  const text =
    item.code === 'submit_blocked'
      ? t(item.detail === 'dialog' ? 'chat.submitBlocked.dialog' : 'chat.submitBlocked.draft')
      : item.code === 'answer_expired'
        ? t('chat.answerExpired')
        : item.detail
          ? `${title}：${item.detail}`
          : title;
  return (
    <div className={styles.error} role="alert" data-item-id={item.id}>
      <CircleAlert {...ICON_SM} />
      <span className={styles.errorText}>{text}</span>
      <button type="button" className={styles.errorAction} onClick={onShowTerminal}>
        {t('chat.showTerminal')}
      </button>
    </div>
  );
}

/** A slash command's output, or a word about where it went when it draws in the terminal. */
export function CommandRow({
  item,
  onShowTerminal,
}: {
  item: Extract<ChatItem, { kind: 'command' }>;
  onShowTerminal: () => void;
}) {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  useOpenOnFind(() => setIsOpen(true), item.id);
  const { name, text } = item;
  if (!text) {
    return (
      <SystemRow itemId={item.id}>
        {t('chat.commandInTerminal', { name })}{' '}
        <button type="button" className={styles.link} onClick={onShowTerminal}>
          {t('chat.showTerminal')}
        </button>
      </SystemRow>
    );
  }
  const lines = text.split('\n');
  const isLong = lines.length > FOLDED_LINES;
  return (
    <SystemRow itemId={item.id}>
      <span className={styles.commandText}>
        {isLong && !isOpen ? lines.slice(0, FOLDED_LINES).join('\n') : text}
      </span>
      {isLong && (
        <button
          type="button"
          className={styles.link}
          aria-expanded={isOpen}
          onClick={() => setIsOpen((open) => !open)}
        >
          {isOpen ? t('chat.showLess') : t('chat.showMore')}
          {isOpen ? <ChevronDown {...ICON_SM} /> : <ChevronRight {...ICON_SM} />}
        </button>
      )}
    </SystemRow>
  );
}
