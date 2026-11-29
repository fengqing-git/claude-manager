import { useNavigate } from '@tanstack/react-router';
import { ArrowLeftRight, FolderOpen, MessagesSquare, ToggleRight } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useUpdatePreferences } from '@/ipc/mutations';
import { usePreferences } from '@/ipc/queries';
import { isWindows } from '@/lib/platform';
import { Button } from '@/ui/Button';
import styles from './ConversationSyncNotice.module.css';

function Point({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <li className={styles.point}>
      <span className={styles.pointIcon} aria-hidden="true">
        {icon}
      </span>
      <span>{children}</span>
    </li>
  );
}

/**
 * Says once, after the first-run flow, that conversations now follow the person between
 * accounts and this computer. Either answer marks it told; a failed save asks again next launch.
 */
export function ConversationSyncNotice() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { data: preferences } = usePreferences();
  const update = useUpdatePreferences();
  const [isAnswered, setAnswered] = useState(false);
  const isOpen =
    preferences?.onboardingDone === true &&
    preferences.conversationSyncIntroduced === false &&
    !isAnswered;
  const windows = isWindows();

  const answer = (showSettings: boolean) => {
    setAnswered(true);
    update.mutate({ conversationSyncIntroduced: true });
    if (showSettings) {
      void navigate({ to: '/settings/$section', params: { section: 'conversations' } });
    }
  };

  return (
    <ModalOverlay
      data-modal-overlay
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!open) answer(false);
      }}
      isDismissable
      className={styles.overlay}
    >
      <Modal className={styles.modal}>
        <Dialog className={styles.dialog}>
          <span className={styles.tile} aria-hidden="true">
            <MessagesSquare />
          </span>
          <Heading slot="title" className={styles.title}>
            {t('settings.conversations.notice.title')}
          </Heading>
          <ul className={styles.points}>
            <Point icon={<ArrowLeftRight />}>
              {t(
                windows
                  ? 'settings.conversations.notice.windows.everywhere'
                  : 'settings.conversations.notice.everywhere',
              )}
            </Point>
            <Point icon={<FolderOpen />}>{t('settings.conversations.notice.scope')}</Point>
            <Point icon={<ToggleRight />}>{t('settings.conversations.notice.turnOff')}</Point>
          </ul>
          <div className={styles.actions}>
            <Button onPress={() => answer(true)}>
              {t('settings.conversations.notice.openSettings')}
            </Button>
            <Button variant="primary" autoFocus onPress={() => answer(false)}>
              {t('settings.conversations.notice.done')}
            </Button>
          </div>
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
