import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { DesktopAppIcon } from '@/features/accounts/desktop/desktopIcon';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import type { ModalProps } from '@/ui/Sheet';
import styles from './MoveDialog.module.css';
import type { MoveChoice } from './moveFlow';
import type { Work } from './work';

export interface MoveDialogProps extends ModalProps {
  work: Work;
  /** Heard once; null leaves the conversation here. */
  answer: (choice: MoveChoice | null) => void;
}

/**
 * The conversation still works here, and only one side may write in it: whether it goes to
 * Claude Desktop once that is done, or stops now and goes at once.
 */
export function MoveDialog({ work, answer, ...props }: MoveDialogProps) {
  const { t, i18n } = useTranslation();
  const { isOpen } = props;
  // Closed without an answer, the sign-in screen having come over it too: the conversation stays.
  useEffect(() => {
    if (!isOpen) answer(null);
  }, [isOpen, answer]);
  // So it does once another dialog took its place. React's trial unmount in development comes
  // back before the timer.
  const leaving = useRef<number | undefined>(undefined);
  useEffect(() => {
    window.clearTimeout(leaving.current);
    return () => {
      leaving.current = window.setTimeout(() => answer(null));
    };
  }, [answer]);

  const decide = (choice: MoveChoice, close: () => void) => {
    answer(choice);
    close();
  };

  const { kind, tasks, queued, button } = work;
  const cutOff = [
    t(`continueInDesktop.ask.now.${kind}`, { count: tasks }),
    ...(kind !== 'tasks' && tasks > 0
      ? [t('continueInDesktop.ask.tasksToo', { count: tasks })]
      : []),
    ...(queued > 0
      ? [
          button
            ? t('continueInDesktop.ask.kept', { count: queued, button: t(`chat.queue.${button}`) })
            : t('continueInDesktop.ask.queued', { count: queued }),
        ]
      : []),
  ].join(i18n.language === 'en' ? ' ' : '');

  return (
    <AlertDialog
      {...props}
      tone="info"
      icon={<DesktopAppIcon />}
      title={t(`continueInDesktop.ask.title.${kind}`)}
      actions={(close) => (
        <div className={styles.stack}>
          <Button
            variant="primary"
            autoFocus
            onPress={() => decide('wait', close)}
            className={styles.wide}
          >
            {t('continueInDesktop.ask.wait')}
          </Button>
          <Button onPress={() => decide('stop', close)} className={styles.wide}>
            {t('continueInDesktop.ask.stop')}
          </Button>
          <Button onPress={close} className={styles.wide}>
            {t('common.cancel')}
          </Button>
        </div>
      )}
    >
      <p>{t('continueInDesktop.ask.body')}</p>
      <p>{cutOff}</p>
    </AlertDialog>
  );
}
