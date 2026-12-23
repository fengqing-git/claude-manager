import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import shared from '@/features/settings/sections/settings.module.css';
import { toApiError } from '@/ipc/errors';
import type { DevStatus } from '@/ipc/types';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { StoreClosedState } from '../StoreClosedState';
import { useIsStoreClosed } from '../useIsStoreClosed';
import applyStyles from './apply/Apply.module.css';
import { DeveloperApplication } from './apply/DeveloperApplication';
import { SignInPrompt } from './apply/SignInPrompt';
import { DevInstallSheet } from './DevInstallSheet';
import { DevModeGroup } from './DevModeGroup';
import { DevPluginList } from './DevPluginList';
import { DocsGroup } from './DocsGroup';
import { DeveloperKeysGroup } from './keys/DeveloperKeysGroup';
import { LoadGroup } from './LoadGroup';
import { DeveloperProfileGroup } from './profile/DeveloperProfileGroup';
import { useDevPreview } from './useDevActions';
import { useDevStatus } from './useDevStatus';

/**
 * Developer mode's own groups show for a developer, while the store is being asked, and for
 * anyone it still concerns: on, holding plugins from folders, or just turned off by itself.
 */
function showsDevMode(status: DevStatus): boolean {
  switch (status.access) {
    case 'developer':
    case 'suspended':
    case 'checking':
    case 'unknown':
      return true;
    case 'signedOut':
    case 'notDeveloper':
      return status.enabled || status.plugins.length > 0 || status.turnedOff !== null;
  }
}

/**
 * 「設定 › 開發者」: the documentation, for anyone; developer mode on or off, loading a plugin
 * from a folder with the build in view, and the plugins loaded so far; the keys a developer
 * gives Claude Code outside the app; and for a member who is not a developer yet, applying to
 * be one, or that the store isn't open to them.
 */
export function DeveloperSettings() {
  const { t } = useTranslation();
  const query = useDevStatus();
  const { preview, dismiss } = useDevPreview();
  const isStoreClosed = useIsStoreClosed();
  const status = query.data;

  if (!status) {
    return (
      <div className={shared.stack}>
        <DocsGroup />
        {query.error ? (
          <ErrorNotice
            error={toApiError(query.error)}
            title={t('developer.loadFailed')}
            extraActions={[
              { id: 'retry', label: t('common.retry'), onPress: () => void query.refetch() },
            ]}
          />
        ) : (
          <SettingsGroup>
            <SettingsRow label={t('developer.mode.label')} aria-busy="true">
              <span className={shared.placeholder} data-size="switch" />
              <span className="visually-hidden" role="status">
                {t('common.loading')}
              </span>
            </SettingsRow>
          </SettingsGroup>
        )}
      </div>
    );
  }

  const isDeveloper = status.access === 'developer' || status.access === 'suspended';
  return (
    <div className={shared.stack}>
      <DocsGroup />
      {status.access === 'signedOut' && <SignInPrompt />}
      {showsDevMode(status) && <DevModeGroup status={status} />}
      {status.enabled && <LoadGroup status={status} />}
      {status.plugins.length > 0 && <DevPluginList status={status} />}
      {status.access === 'notDeveloper' &&
        (isStoreClosed ? (
          <SettingsGroup>
            <SettingsRow>
              <StoreClosedState place="developer" className={applyStyles.empty} />
            </SettingsRow>
          </SettingsGroup>
        ) : (
          <DeveloperApplication />
        ))}
      {isDeveloper && <DeveloperProfileGroup isSuspended={status.access === 'suspended'} />}
      {isDeveloper && <DeveloperKeysGroup isSuspended={status.access === 'suspended'} />}
      {preview && (
        <DevInstallSheet
          preview={preview}
          status={status}
          isOpen
          onOpenChange={(isOpen) => {
            if (!isOpen) dismiss();
          }}
        />
      )}
    </div>
  );
}
