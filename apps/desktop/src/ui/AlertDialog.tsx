import type { ReactNode } from 'react';
import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import styles from './AlertDialog.module.css';
import { classNames } from './classNames';

export interface AlertDialogProps {
  isOpen?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
  title: ReactNode;
  /** Drawn above the title, such as a warning symbol. */
  icon?: ReactNode;
  /**
   * The icon's tint: a warning by default, red for what destroys, violet for a review, the
   * accent for a gentle note that nothing is wrong.
   */
  tone?: 'neutral' | 'danger' | 'review' | 'info';
  /** Buttons; the safe choice should come first and receive focus. */
  actions: (close: () => void) => ReactNode;
  /** Esc closes the dialog; turn off while work runs that its own buttons wait for. */
  isDismissable?: boolean;
  children?: ReactNode;
  className?: string;
}

/** Asks for a decision before something important happens. */
export function AlertDialog({
  isOpen,
  onOpenChange,
  title,
  icon,
  tone = 'neutral',
  actions,
  isDismissable = true,
  children,
  className,
}: AlertDialogProps) {
  return (
    <ModalOverlay
      data-modal-overlay
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      isKeyboardDismissDisabled={!isDismissable}
      className={styles.overlay}
    >
      <Modal className={classNames(styles.modal, className)} data-tone={tone}>
        <Dialog role="alertdialog" className={styles.dialog}>
          {({ close }) => (
            <>
              {icon && <div className={styles.icon}>{icon}</div>}
              <Heading slot="title" className={styles.title}>
                {title}
              </Heading>
              {children && <div className={styles.message}>{children}</div>}
              <div className={styles.actions}>{actions(close)}</div>
            </>
          )}
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
