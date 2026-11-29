import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { PairedPhone } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { Chip } from '@/ui/Chip';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { PhoneActivity } from './PhoneActivity';
import { PhoneGlyph } from './PhoneGlyph';
import { PhoneNameRow } from './PhoneNameRow';
import styles from './PhoneSheet.module.css';
import { PhoneSwitches } from './PhoneSwitches';
import { phoneState, platformName } from './phoneText';
import { RemovePhoneDialog } from './RemovePhoneDialog';
import type { useRemoteActions } from './useRemoteActions';

export interface PhoneSheetProps extends ModalProps {
  phone: PairedPhone;
  actions: ReturnType<typeof useRemoteActions>;
  /** Opened from 「重新命名…」: the name is already being edited. */
  startsRenaming?: boolean;
}

/**
 * One phone up close: what it is and when it was last seen, its name here, its two switches,
 * what it did lately, and removing it.
 */
export function PhoneSheet({ phone, actions, startsRenaming = false, ...props }: PhoneSheetProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow();
  const [isRenaming, setRenaming] = useState(startsRenaming);
  const [isRemoving, setRemoving] = useState(false);
  const state = phoneState(phone, (at) => format.relative(at, now), t);

  return (
    <>
      <Sheet
        {...props}
        size="medium"
        isDismissable={!isRenaming}
        leading={<PhoneGlyph platform={phone.platform} size="large" isOnline={phone.isOnline} />}
        title={<span className={styles.titleText}>{phone.name}</span>}
        description={
          <span className={styles.subtitle}>
            <span>
              {platformName(phone.platform, t)} ·{' '}
              {t('settings.phone.version', { version: phone.appVersion })} ·{' '}
              <span data-problem={state.isProblem || undefined}>{state.text}</span>
            </span>
            {phone.isConnected && (
              <Chip variant="ok" className={styles.chip}>
                {t('settings.phone.inUse')}
              </Chip>
            )}
          </span>
        }
        footer={(close) => (
          <>
            <Button tone="danger" className={styles.remove} onPress={() => setRemoving(true)}>
              {t('settings.phone.removeMenu')}
            </Button>
            <Button variant="primary" onPress={close}>
              {t('common.done')}
            </Button>
          </>
        )}
      >
        <div className={styles.body}>
          <SettingsGroup>
            <PhoneNameRow phone={phone} isEditing={isRenaming} onEditingChange={setRenaming} />
          </SettingsGroup>
          <PhoneSwitches phone={phone} actions={actions} />
          <PhoneActivity phone={phone} />
        </div>
      </Sheet>
      {isRemoving && (
        <RemovePhoneDialog
          isOpen
          phone={phone}
          onOpenChange={setRemoving}
          onRemoved={() => props.onOpenChange(false)}
        />
      )}
    </>
  );
}
