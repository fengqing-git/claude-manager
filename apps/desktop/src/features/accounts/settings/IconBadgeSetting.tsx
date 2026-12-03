import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { usePreferenceChoices } from '@/features/settings/sections/usePreferenceChoices';
import type { InstanceId } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';

/**
 * This account's Dock or taskbar icons without its avatar. A preference rather than part of the
 * account (`desktopIconAvatarHidden`); the switch for all accounts (設定 › 外觀) comes first.
 */
export function IconBadgeSetting({ instanceId }: { instanceId: InstanceId }) {
  const { t } = useTranslation();
  const { preferences, change } = usePreferenceChoices();
  const descriptionId = useId();
  if (!preferences) return null;
  const hidden = preferences.desktopIconAvatarHidden;
  const label = t('accountSettings.iconBadge.hide');
  const description = !preferences.desktopIconAvatar
    ? 'accountSettings.iconBadge.offForAll'
    : isWindows()
      ? 'accountSettings.iconBadge.windows.description'
      : 'accountSettings.iconBadge.description';

  return (
    <SettingsRow label={label} description={t(description)} descriptionId={descriptionId}>
      <Switch
        aria-label={label}
        aria-describedby={descriptionId}
        isDisabled={!preferences.desktopIconAvatar}
        isSelected={hidden.includes(instanceId)}
        onChange={(isHidden) =>
          // The patch replaces the whole set.
          change({
            desktopIconAvatarHidden: isHidden
              ? [...hidden, instanceId]
              : hidden.filter((id) => id !== instanceId),
          })
        }
      />
    </SettingsRow>
  );
}
