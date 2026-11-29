import { Building2, CircleSlash, CornerDownRight } from 'lucide-react';
import { useId, useState } from 'react';
import { RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { type StartSide, setStartWith } from '@/app/uiPreferences';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { Checkbox } from '@/ui/Checkbox';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { useAccountDesktop } from '../desktop/useAccountDesktop';
import { SideCard } from './SideCard';
import styles from './StartChoiceSheet.module.css';
import { desktopUnavailable } from './startSides';
import { useStartAccount } from './useStartAccount';

export interface StartChoiceSheetProps extends ModalProps {
  instanceId: InstanceId;
}

/**
 * Pressing Start on an account that asks each time: 桌面版 or 終端機版, as two large cards.
 * Arrows move between them, Return starts, Esc leaves the account as it was. The lighter
 * 終端機版 comes chosen; 桌面版 says on its card when it can't open.
 */
export function StartChoiceSheet({ instanceId, ...props }: StartChoiceSheetProps) {
  const { t } = useTranslation();
  const view = useInstanceById(instanceId);
  const desktop = useAccountDesktop(instanceId);
  const starter = useStartAccount();
  const showError = useErrorToast();
  const [picked, setPicked] = useState<StartSide>('terminal');
  const [isRemembered, setRemembered] = useState(false);
  const reasonId = useId();
  if (!view) return null;

  const unavailable = desktopUnavailable(view, desktop);
  const side: StartSide = unavailable ? 'terminal' : picked;
  // What the 桌面版 card says under its summary: why it can't open, a seat's sign-in, or where.
  const desktopNote = unavailable
    ? {
        detail: t(`startChoice.unavailable.${unavailable}`),
        detailIcon: <CircleSlash />,
        detailTone: 'blocked' as const,
      }
    : view.status.monitored
      ? {
          detail: t('desktopApp.monitoredHint'),
          detailIcon: <Building2 />,
          detailTone: 'note' as const,
        }
      : { detail: t('startChoice.desktop.detail'), detailIcon: <CornerDownRight /> };
  const begin = (close: () => void) => {
    if (isRemembered) setStartWith(instanceId, side);
    close();
    starter.open[side](view, (error) => showError(error, { instanceId }));
  };

  return (
    <Sheet
      {...props}
      title={t('startChoice.title', { name: view.instance.name })}
      description={t('startChoice.description')}
      leading={<AccountAvatar instance={view.instance} size="medium" />}
      className={styles.sheet}
      footer={(close) => (
        <>
          <Checkbox
            isSelected={isRemembered}
            onChange={setRemembered}
            description={t('startChoice.rememberHint')}
            className={styles.remember}
          >
            {t('startChoice.remember')}
          </Checkbox>
          <Button onPress={close}>{t('common.cancel')}</Button>
          <Button variant="primary" onPress={() => begin(close)}>
            {t('common.start')}
          </Button>
        </>
      )}
    >
      {(close) => (
        <RadioGroup
          aria-label={t('startChoice.sides')}
          // Arrows skip a card that can't be picked, so the group says why on entering it.
          aria-describedby={unavailable ? reasonId : undefined}
          orientation="horizontal"
          value={side}
          onChange={(next) => setPicked(next as StartSide)}
          className={styles.sides}
        >
          <SideCard
            side="desktop"
            onEnter={() => begin(close)}
            name={t('startChoice.desktop.name')}
            summary={t('startChoice.desktop.summary')}
            isDisabled={unavailable !== null}
            {...desktopNote}
          />
          <SideCard
            side="terminal"
            onEnter={() => begin(close)}
            name={t('startChoice.terminal.name')}
            summary={t('startChoice.terminal.summary')}
            detail={t('startChoice.terminal.detail')}
            detailIcon={<CornerDownRight />}
            autoFocus
          />
          {unavailable && (
            <span id={reasonId} className="visually-hidden">
              {desktopNote.detail}
            </span>
          )}
        </RadioGroup>
      )}
    </Sheet>
  );
}
