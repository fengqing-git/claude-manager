import { ArrowRightLeft, MessageSquarePlus, SquareTerminal } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { joinedCjk } from '@/lib/format';
import { showChatPane } from '../chatActions';
import { useChatStore } from '../chatStore';
import { ChatButton } from '../kit/ChatButton';
import { ICON, ICON_SM } from '../kit/icons';
import styles from './AccountSwitchNotice.module.css';
import { startFresh } from './freshStart';
import { handoverSummary } from './handoverSummary';

/**
 * Above the conversation while Claude Code asks in the terminal whether to go on with a
 * conversation another account started, and the app left that to the person: why, what the
 * terminal's choices do, and two ways around it here.
 */
export function AccountSwitchNotice({ tabId }: { tabId: string }) {
  const { t } = useTranslation();
  const titleId = useId();
  const dialog = useChatStore((state) => state.chats[tabId]?.accountDialog ?? null);
  if (!dialog) return null;

  const isNamed = dialog.reason === 'unknown' && dialog.startedAs && dialog.signedInAs;
  const why = joinedCjk(
    t(`crossAccount.notice.${isNamed ? 'unknownNamed' : dialog.reason}`, {
      startedAs: dialog.startedAs ?? t('crossAccount.notice.someone'),
      signedInAs: dialog.signedInAs ?? t('crossAccount.notice.current'),
    }),
  );
  const startNew = () => {
    const { chats, viewers } = useChatStore.getState();
    // On the daemon's engine older items come a page at a time: a first request may be missing.
    const isWhole = (viewers[tabId]?.viewer.earlier ?? null) === null;
    startFresh(tabId, handoverSummary(chats[tabId]?.items ?? [], isWhole, t));
  };

  return (
    <div className={styles.top}>
      <section className={styles.notice} aria-labelledby={titleId}>
        <span className={styles.mark} aria-hidden="true">
          <ArrowRightLeft {...ICON} />
        </span>
        <div className={styles.body}>
          <p id={titleId} className={styles.title}>
            {t('crossAccount.notice.title')}
          </p>
          <p className={styles.why} role="status">
            {why}
          </p>
          <p className={styles.options}>{t('crossAccount.notice.options')}</p>
          <div className={styles.actions}>
            <ChatButton
              size="small"
              variant="primary"
              onPress={() => showChatPane(tabId, 'terminal')}
            >
              <SquareTerminal {...ICON_SM} />
              {t('chat.showTerminal')}
            </ChatButton>
            <ChatButton size="small" onPress={startNew}>
              <MessageSquarePlus {...ICON_SM} />
              {t('crossAccount.notice.freshStart')}
            </ChatButton>
          </div>
        </div>
      </section>
    </div>
  );
}
