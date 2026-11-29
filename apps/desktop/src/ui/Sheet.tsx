import { X } from 'lucide-react';
import type { ReactNode } from 'react';
import { Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { classNames } from './classNames';
import { IconButton } from './IconButton';
import styles from './Sheet.module.css';

type Render = ReactNode | ((close: () => void) => ReactNode);

/** Props every app-level sheet and dialog takes from the dialog host. */
export interface ModalProps {
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}

export interface SheetProps {
  /** Controlled open state; omit inside a DialogTrigger. */
  isOpen?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
  title: ReactNode;
  description?: ReactNode;
  size?: 'small' | 'medium' | 'large';
  /** Clicking outside closes the sheet; turn off while a form has unsaved input. */
  isDismissable?: boolean;
  /**
   * Shows the close button and lets Escape close the sheet; turn off while work runs that
   * the sheet's own buttons stop.
   */
  isClosable?: boolean;
  footer?: Render;
  /** Content placed before the title, such as an account avatar. */
  leading?: ReactNode;
  children: Render;
  className?: string;
  /** Replaces the body's padding, for layouts such as a sidebar of sections. */
  bodyClassName?: string;
}

function render(content: Render | undefined, close: () => void): ReactNode {
  return typeof content === 'function' ? content(close) : content;
}

/** A modal panel for forms and settings, on an opaque surface. */
export function Sheet({
  isOpen,
  onOpenChange,
  title,
  description,
  size = 'medium',
  isDismissable = true,
  isClosable = true,
  footer,
  leading,
  children,
  className,
  bodyClassName,
}: SheetProps) {
  const { t } = useTranslation();
  return (
    <ModalOverlay
      data-modal-overlay
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      isDismissable={isDismissable && isClosable}
      isKeyboardDismissDisabled={!isClosable}
      className={styles.overlay}
    >
      <Modal className={classNames(styles.modal, className)} data-size={size}>
        <Dialog className={styles.dialog}>
          {({ close }) => (
            <>
              <header className={styles.header}>
                {leading}
                <div className={styles.titles}>
                  <Heading slot="title" className={styles.title}>
                    {title}
                  </Heading>
                  {description && <p className={styles.description}>{description}</p>}
                </div>
                {isClosable && (
                  <IconButton
                    label={t('common.close')}
                    icon={<X />}
                    size="small"
                    className={styles.close}
                    onPress={close}
                  />
                )}
              </header>
              <div className={classNames(styles.body, bodyClassName)}>
                {render(children, close)}
              </div>
              {footer && <footer className={styles.footer}>{render(footer, close)}</footer>}
            </>
          )}
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
