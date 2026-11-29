import { MessagesSquare } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { BothSidesOpening } from '@/app/dialogs';
import { setBothSidesReminder } from '@/app/uiPreferences';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor } from '@/ipc/desktopApp';
import { toApiError } from '@/ipc/errors';
import { useInstanceById } from '@/ipc/queries';
import type { ApiError, InstanceId } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { InlineError } from '@/ui/InlineError';
import { announce } from '@/ui/LiveRegion';
import type { ModalProps } from '@/ui/Sheet';
import { DesktopAppIcon } from '../desktop/desktopIcon';
import { desktopStatusesOf } from '../desktop/desktopStatuses';
import styles from './BothSidesDialog.module.css';
import { rememberBothChosen } from './startMemory';

export interface BothSidesDialogProps extends ModalProps {
  instanceId: InstanceId;
  opening: BothSidesOpening;
  proceed: () => void;
}

/**
 * The account's other side is in use: one sentence on what both at once cost, then the person
 * decides. Turning to 終端機版 offers to close 桌面版 first, the choice it suggests; keeping both
 * holds until that 桌面版 closes. Opening 桌面版 never closes the conversations here.
 */
export function BothSidesDialog({ instanceId, opening, proceed, ...props }: BothSidesDialogProps) {
  const { t } = useTranslation();
  const host = useHost();
  const view = useInstanceById(instanceId);
  const [isQuiet, setQuiet] = useState(false);
  const [isClosing, setClosing] = useState(false);
  const [failure, setFailure] = useState<ApiError | null>(null);
  const name = view?.instance.name ?? '';
  const isDesktop = opening === 'desktop';
  const bridge = desktopAppFor(host);
  const canClose = !isDesktop && bridge.close !== undefined;
  // Gone means another dialog took this one's place: what it was asked for no longer stands.
  const isShown = useRef(true);
  useEffect(
    () => () => {
      isShown.current = false;
    },
    [],
  );

  const go = (close: () => void) => {
    if (isQuiet) setBothSidesReminder(instanceId, false);
    if (!isDesktop) rememberBothChosen(desktopStatusesOf(bridge), instanceId);
    close();
    proceed();
  };

  // 桌面版 quits as from its own window, which takes a few seconds; the dialog waits with it.
  const closeFirst = async (close: () => void) => {
    setFailure(null);
    setClosing(true);
    announce(t('startChoice.both.closingNow'));
    try {
      await bridge.close?.(instanceId);
    } catch (error) {
      if (!isShown.current) return;
      setFailure(toApiError(error));
      setClosing(false);
      return;
    }
    if (!isShown.current) return;
    setClosing(false);
    if (isQuiet) setBothSidesReminder(instanceId, false);
    close();
    proceed();
  };

  const failureText = failure && {
    title: t('startChoice.both.closeFailed', { name }),
    hint:
      failure.code === 'busy'
        ? t('startChoice.both.stillClosing')
        : describeError(failure, currentLanguage()).hint,
  };

  return (
    <AlertDialog
      {...props}
      tone="info"
      icon={isDesktop ? <MessagesSquare /> : <DesktopAppIcon />}
      title={t(`startChoice.both.${opening}.title`)}
      isDismissable={!isClosing}
      actions={(close) =>
        canClose ? (
          <div className={styles.stack}>
            <Button
              variant="primary"
              autoFocus
              isPending={isClosing}
              onPress={() => void closeFirst(close)}
              className={styles.wide}
            >
              {opening === 'switch'
                ? t('startChoice.both.closeAndSwitch')
                : t('startChoice.both.closeFirst')}
            </Button>
            <Button isDisabled={isClosing} onPress={() => go(close)} className={styles.wide}>
              {t('startChoice.both.keepBoth')}
            </Button>
            <Button isDisabled={isClosing} onPress={close} className={styles.wide}>
              {t('common.cancel')}
            </Button>
          </div>
        ) : (
          <>
            <Button onPress={close}>{t('common.cancel')}</Button>
            <Button variant="primary" autoFocus onPress={() => go(close)}>
              {isDesktop ? t('startChoice.both.openDesktop') : t('startChoice.both.keepBoth')}
            </Button>
          </>
        )
      }
    >
      <p>{t(`startChoice.both.${opening}.body`, { name })}</p>
      {failureText && (
        <div role="alert">
          <InlineError title={failureText.title} hint={failureText.hint} />
        </div>
      )}
      <Checkbox
        isSelected={isQuiet}
        isDisabled={isClosing}
        onChange={setQuiet}
        className={styles.quiet}
      >
        {t('startChoice.both.noMore')}
      </Checkbox>
    </AlertDialog>
  );
}
