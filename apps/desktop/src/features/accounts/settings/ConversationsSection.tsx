import { useTranslation } from 'react-i18next';
import { useSyncForAccount, useSyncForAll } from '@/features/conversations/conversationSync';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { InstanceView } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import styles from './sections.module.css';
import { useInstanceUpdate } from './useInstanceUpdate';

/** This account's own conversation-sync switch; the one for every account wins over it. */
export function ConversationsSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const update = useInstanceUpdate(view);
  const isOnForAll = useSyncForAll();
  // The switch moves at once; mounting the shared conversations can take a moment.
  const isOn = useSyncForAccount()(view);
  const isPaused = isOnForAll === false;
  const label = t('accountSettings.conversationSync');
  return (
    <div className={styles.section}>
      <SettingsGroup footer={t('accountSettings.conversationSyncOff')}>
        <SettingsRow
          label={label}
          description={
            isPaused
              ? t('accountSettings.conversationSyncPaused')
              : t(
                  isWindows()
                    ? 'accountSettings.windows.conversationSyncScope'
                    : 'accountSettings.conversationSyncScope',
                )
          }
        >
          <Switch
            aria-label={label}
            isSelected={isOn}
            isDisabled={isPaused}
            onChange={(next) => update.apply({ syncHostSessions: next })}
          />
        </SettingsRow>
      </SettingsGroup>
      {update.error && <ErrorNotice error={update.error} instanceId={view.instance.id} />}
    </div>
  );
}
