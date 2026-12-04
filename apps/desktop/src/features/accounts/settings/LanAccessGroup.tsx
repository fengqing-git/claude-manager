import { useId } from 'react';
import { Link } from 'react-aria-components';
import { Trans, useTranslation } from 'react-i18next';
import type { InstanceView } from '@/ipc/types';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import { useShowAccountSettingsSection } from '../accountSettingsNavigation';
import { useGuestBrowser } from '../browser/guestBrowser';
import styles from './sections.module.css';
import { usePendingInstancePatch } from './usePendingInstancePatch';

/** Outbound reach into the LAN; connections from the LAN into Linux are service ports. */
export function LanAccessGroup({
  view,
  onChange,
}: {
  view: InstanceView;
  onChange: (lanAccess: boolean) => void;
}) {
  const { t } = useTranslation();
  const descriptionId = useId();
  const showSection = useShowAccountSettingsSection();
  const pending = usePendingInstancePatch()(view.instance.id);
  const lanAccess = pending.lanAccess ?? view.instance.lanAccess;
  const isGuest = useGuestBrowser();
  // No account browser to speak of where Chrome is inside the sandbox.
  const words = isGuest ? 'accountSettings.lan.guest' : 'accountSettings.lan';
  const label = t(`${words}.switch`);
  return (
    <SettingsGroup
      title={t('accountSettings.lan.title')}
      footer={
        <Trans
          i18nKey="accountSettings.lan.inbound"
          values={{ section: t('accountSettings.sections.ports') }}
          components={{
            ports: showSection ? (
              <Link className={styles.link} onPress={() => showSection('ports')} />
            ) : (
              <span />
            ),
          }}
        />
      }
    >
      <SettingsRow
        label={label}
        descriptionId={descriptionId}
        description={
          <>
            <span className={styles.descriptionPart}>{t(`${words}.description`)}</span>
            {/* Keeps the two sentences apart when read out as one description. */}{' '}
            <span className={styles.descriptionPart}>{t(`${words}.caution`)}</span>
          </>
        }
      >
        <Switch
          aria-label={label}
          aria-describedby={descriptionId}
          isSelected={lanAccess}
          onChange={onChange}
        />
      </SettingsRow>
    </SettingsGroup>
  );
}
