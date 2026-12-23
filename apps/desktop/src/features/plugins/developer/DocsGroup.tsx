import { ArrowUpRight } from 'lucide-react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { displayLink } from '@/features/sharePages/pageText';
import { toLanguage } from '@/i18n';
import { useHost } from '@/ipc/DaemonProvider';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { developerDocsUrl } from './developerDocs';
import styles from './profile/Profile.module.css';

/** 「開發文件」, opening in this computer's browser: there for anyone, a developer or not. */
export function DocsGroup() {
  const { t, i18n } = useTranslation();
  const host = useHost();
  const url = developerDocsUrl(toLanguage(i18n.language));
  const label = t('developer.docs.label');
  const place = displayLink(url);
  return (
    <SettingsGroup>
      <SettingsRow label={label} description={t('developer.docs.description')}>
        <Link
          className={styles.linkValue}
          aria-label={t('developer.profile.link.open', { label, place })}
          onPress={() => void host.openExternal(url)}
        >
          <span className={styles.linkText}>{place}</span>
          <ArrowUpRight aria-hidden="true" />
        </Link>
      </SettingsRow>
    </SettingsGroup>
  );
}
