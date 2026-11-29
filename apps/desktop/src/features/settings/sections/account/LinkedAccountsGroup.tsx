import { useTranslation } from 'react-i18next';
import { MethodMark } from '@/features/auth/MethodMark';
import { useLinkedIdentities } from '@/ipc/queries';
import { formatDate } from '@/lib/format';
import { Collapse } from '@/lib/motion/Collapse';
import { useFormat } from '@/lib/useFormat';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import styles from './SignInGroups.module.css';

/** 「已連結的帳戶」: the GitHub and Google accounts the person signed in with, to read only. */
export function LinkedAccountsGroup() {
  const { t } = useTranslation();
  const format = useFormat();
  const identities = useLinkedIdentities().data ?? [];
  return (
    <Collapse isOpen={identities.length > 0} gap="20px">
      <SettingsGroup
        title={t('accountSection.linked.title')}
        description={t('accountSection.linked.description')}
        asList
      >
        {identities.map((identity) => {
          const details = `${t(`signIn.web.name.${identity.provider}`)} · ${t(
            'accountSection.linked.since',
            { date: formatDate(identity.createdAt, format.locale) },
          )}`;
          return (
            <SettingsRow
              key={`${identity.provider}:${identity.email}`}
              as="li"
              className={styles.row}
            >
              <div className={styles.item}>
                <span className={styles.glyph} aria-hidden="true">
                  <MethodMark method={identity.provider} />
                </span>
                <div className={styles.text}>
                  <span className={`${styles.name} selectable`} title={identity.email}>
                    {identity.email}
                  </span>
                  <span className={styles.detail}>{details}</span>
                </div>
              </div>
            </SettingsRow>
          );
        })}
      </SettingsGroup>
    </Collapse>
  );
}
