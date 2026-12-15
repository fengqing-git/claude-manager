import { Globe } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import { desktopAppFor, isFolderProblem, isNotClosed } from '@/ipc/desktopApp';
import { toApiError } from '@/ipc/errors';
import { useInstanceById } from '@/ipc/queries';
import type { ApiError, DesktopApp, InstanceId } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { announce } from '@/ui/LiveRegion';
import type { ModalProps } from '@/ui/Sheet';
import { DesktopAppIcon } from './desktopIcon';
import styles from './OpenElsewhereDialog.module.css';

/** The apps asked about right now, so that another refusal of one doesn't ask all over again. */
const asking = new Set<string>();

const askingKey = (instance: InstanceId, app: DesktopApp) => `${instance} ${app}`;

export function isAskingAbout(instance: InstanceId, app: DesktopApp): boolean {
  return asking.has(askingKey(instance, app));
}

export interface OpenElsewhereDialogProps extends ModalProps {
  instanceId: InstanceId;
  app: DesktopApp;
}

/**
 * The account's app the person opened is shown by another Claude Manager, on another computer
 * or in another window, and nothing says which. Closing it there is the person's call: it quits
 * as from its own menu, so Cancel comes first, and the dialog waits until it opens here.
 */
export function OpenElsewhereDialog({
  instanceId,
  app,
  onOpenChange,
  ...props
}: OpenElsewhereDialogProps) {
  const { t } = useTranslation();
  const host = useHost();
  const view = useInstanceById(instanceId);
  const [isWorking, setWorking] = useState(false);
  const [failure, setFailure] = useState<ApiError | null>(null);
  const bridge = desktopAppFor(host);
  const canTakeOver = bridge.takeOver !== undefined;
  const which = app === 'chrome' ? 'chrome' : 'desktop';
  const named = app === 'chrome' ? 'chrome' : undefined;
  const name = view?.instance.name ?? '';
  const { isOpen } = props;
  // Gone means another dialog took this one's place: what it was asked for no longer stands.
  const isShown = useRef(true);
  // Taken over, or left there: closing tells the shell nothing more.
  const isAnswered = useRef(false);
  useEffect(
    () => () => {
      isShown.current = false;
    },
    [],
  );
  useEffect(() => {
    if (!isOpen) return;
    const key = askingKey(instanceId, app);
    asking.add(key);
    return () => {
      asking.delete(key);
    };
  }, [isOpen, instanceId, app]);

  const takeOver = async (close: () => void) => {
    setFailure(null);
    setWorking(true);
    announce(t(`desktopApp.elsewhere.${which}Closing`));
    try {
      await bridge.takeOver?.(instanceId, named);
    } catch (error) {
      if (!isShown.current) return;
      setFailure(toApiError(error));
      setWorking(false);
      return;
    }
    isAnswered.current = true;
    if (isShown.current) close();
  };

  // Closed by Cancel, 「知道了」 or Esc, the person leaves it there: the shell forgets the
  // refusal, so a reloaded window doesn't ask again.
  const changeOpen = (open: boolean) => {
    if (!open && !isAnswered.current) {
      isAnswered.current = true;
      void bridge.dismiss?.(instanceId, named).catch(() => {});
    }
    onOpenChange(open);
  };

  const failureHint = (error: ApiError) => {
    if (isNotClosed(error)) return t('desktopApp.elsewhere.notClosed');
    const text = describeError(error, currentLanguage());
    if (!isFolderProblem(error)) return text.hint;
    return t('desktopApp.elsewhere.noFolder', { problem: text.title, fix: text.hint });
  };

  const failureText = failure && {
    title: t(`desktopApp.elsewhere.${which}Failed`),
    hint: failureHint(failure),
  };

  return (
    <AlertDialog
      {...props}
      onOpenChange={changeOpen}
      tone="info"
      icon={app === 'chrome' ? <Globe /> : <DesktopAppIcon />}
      title={t(`desktopApp.elsewhere.${which}Title`, { name })}
      isDismissable={!isWorking}
      actions={(close) =>
        canTakeOver ? (
          <>
            <Button autoFocus isDisabled={isWorking} onPress={close}>
              {t('common.cancel')}
            </Button>
            <Button variant="primary" isPending={isWorking} onPress={() => void takeOver(close)}>
              {t('desktopApp.elsewhere.takeOver')}
            </Button>
          </>
        ) : (
          <Button variant="primary" autoFocus onPress={close}>
            {t('desktopApp.elsewhere.gotIt')}
          </Button>
        )
      }
    >
      <p>{t(canTakeOver ? 'desktopApp.elsewhere.body' : 'desktopApp.elsewhere.closeThere')}</p>
      {isWorking && <p className={styles.wait}>{t('desktopApp.elsewhere.wait')}</p>}
      {failureText && (
        <div role="alert">
          <InlineError title={failureText.title} hint={failureText.hint} />
        </div>
      )}
    </AlertDialog>
  );
}
