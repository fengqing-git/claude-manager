import { Building2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useSetCrossAccountConsent } from '@/ipc/mutations';
import { useInstances, usePreferences } from '@/ipc/queries';
import { EmptyState } from '@/ui/EmptyState';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import shared from '../settings.module.css';
import styles from './CrossAccountSettings.module.css';
import { LoginRow } from './LoginRow';
import { OrganizationGroup } from './OrganizationGroup';
import { hasSwitch, organizationsOf } from './organizations';

/**
 * Whether the app answers Claude Code's question about a conversation another account of the same
 * organization started, by copying it to the account going on (`docs/cross-account.md`): one
 * switch per organization with two emails or more.
 */
export function CrossAccountSettings() {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const { data: instances } = useInstances();
  const { data: preferences } = usePreferences();
  const setConsent = useSetCrossAccountConsent({ onError: (error) => showError(error) });
  const lead = <p className={styles.lead}>{t('crossAccount.settings.lead')}</p>;
  if (!instances || !preferences) return <div className={shared.stack}>{lead}</div>;

  const organizations = organizationsOf(instances, preferences.crossAccountConsents ?? []);
  const switched = organizations.filter(hasSwitch);
  const single = organizations.filter((organization) => !hasSwitch(organization));
  const unnamed = t('crossAccount.settings.unnamed');
  return (
    <div className={shared.stack}>
      {lead}
      {organizations.length === 0 && (
        <SettingsGroup>
          <SettingsRow>
            <EmptyState
              className={styles.empty}
              headingLevel={3}
              icon={<Building2 />}
              title={t('crossAccount.settings.empty.title')}
              description={t('crossAccount.settings.empty.description')}
            />
          </SettingsRow>
        </SettingsGroup>
      )}
      {switched.map((organization) => (
        <OrganizationGroup
          key={organization.id}
          organization={organization}
          onChange={(agreed) => setConsent.mutateAsync({ organization: organization.id, agreed })}
        />
      ))}
      {single.length > 0 && (
        <SettingsGroup
          title={t('crossAccount.settings.single.title')}
          footer={t('crossAccount.settings.single.note')}
        >
          {single.flatMap((organization) =>
            organization.logins.map((login) => (
              <LoginRow
                key={`${organization.id} ${login.email}`}
                login={login}
                title={organization.name ?? unnamed}
                isMuted
              />
            )),
          )}
        </SettingsGroup>
      )}
    </div>
  );
}
