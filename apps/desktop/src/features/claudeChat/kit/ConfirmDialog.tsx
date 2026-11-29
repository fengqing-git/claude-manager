import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ChatButton } from './ChatButton';
import styles from './ConfirmDialog.module.css';

/** Asks once before something that can't be taken back. Cancel has the focus. */
export function ConfirmDialog({
  isOpen,
  title,
  body,
  confirmLabel,
  dismissLabel,
  isDanger,
  onOpenChange,
  onConfirm,
}: {
  isOpen: boolean;
  title: string;
  body: string;
  confirmLabel: string;
  /** In place of 「取消」 when the action itself is a cancel, so the two can't be mixed up. */
  dismissLabel?: string;
  isDanger?: boolean;
  onOpenChange: (isOpen: boolean) => void;
  onConfirm: () => void;
}) {
  const { t } = useTranslation();
  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      isDismissable
      className={styles.overlay}
    >
      <Modal className={styles.frame}>
        <Dialog role="alertdialog" className={styles.dialog}>
          {({ close }) => (
            <>
              <Heading slot="title" className={styles.title}>
                {title}
              </Heading>
              <p className={styles.body}>{body}</p>
              <div className={styles.actions}>
                <ChatButton onPress={close} autoFocus>
                  {dismissLabel ?? t('common.cancel')}
                </ChatButton>
                <ChatButton
                  variant={isDanger ? 'danger' : 'primary'}
                  onPress={() => {
                    close();
                    onConfirm();
                  }}
                >
                  {confirmLabel}
                </ChatButton>
              </div>
            </>
          )}
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
