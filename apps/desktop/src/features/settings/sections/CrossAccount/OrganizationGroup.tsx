import { startTransition, useId, useOptimistic, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { formatDate, joinedCjk } from '@/lib/format';
import { useFormat } from '@/lib/useFormat';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import { AgreeDialog } from './AgreeDialog';
import { LoginRow } from './LoginRow';
import type { Organization } from './organizations';

/**
 * One organization's switch over the emails signed in to it. Turning it on asks first; turning it
 * off counts at once.
 */
export function OrganizationGroup({
  organization,
  onChange,
}: {
  organization: Organization;
  onChange: (agreed: boolean) => Promise<unknown>;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const agreedId = useId();
  const name = organization.name ?? t('crossAccount.settings.unnamed');
  const { consent } = organization;
  const [isShownOn, showOn] = useOptimistic(consent !== null);
  const [isAsking, setIsAsking] = useState(false);
  const change = (agreed: boolean) =>
    startTransition(async () => {
      showOn(agreed);
      await onChange(agreed).catch(() => undefined);
    });
  return (
    <>
      <SettingsGroup title={name}>
        <SettingsRow
          label={t('crossAccount.settings.switch')}
          description={
            consent && (
              <span id={agreedId}>
                {joinedCjk(
                  t('crossAccount.settings.agreedOn', {
                    date: formatDate(consent.agreedAt, format.locale),
                  }),
                )}
              </span>
            )
          }
        >
          <Switch
            aria-label={t('crossAccount.settings.switchLabel', { name })}
            aria-describedby={consent ? agreedId : undefined}
            isSelected={isShownOn}
            onChange={(agreed) => (agreed ? setIsAsking(true) : change(false))}
          />
        </SettingsRow>
        {organization.logins.map((login) => (
          <LoginRow key={login.email} login={login} />
        ))}
      </SettingsGroup>
      <AgreeDialog
        name={name}
        isOpen={isAsking}
        onOpenChange={setIsAsking}
        onAgree={() => change(true)}
      />
    </>
  );
}
