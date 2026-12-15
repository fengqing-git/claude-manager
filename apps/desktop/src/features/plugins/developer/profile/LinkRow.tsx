import { ArrowUpRight } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import { Button } from '@/ui/Button';
import { SettingsRow } from '@/ui/SettingsGroup';
import { LINK_ICONS, LinkEditor } from './LinkEditor';
import styles from './Profile.module.css';
import { checkLink, type ProfileLink, shownLink } from './profileLinks';

export interface LinkRowProps {
  member: string;
  field: ProfileLink;
  link: string | null;
  isReadOnly: boolean;
}

/**
 * One of the developer's links: where it goes, opening in the browser as on their plugin
 * pages, and 「編輯」 or 「新增」 to change it in place.
 */
export function LinkRow({ member, field, link, isReadOnly }: LinkRowProps) {
  const { t } = useTranslation();
  const host = useHost();
  const [isEditing, setEditing] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const label = t(`developer.profile.link.${field}`);

  // Editing ends where it began, on the row's button.
  const wasEditing = useRef(false);
  useEffect(() => {
    if (wasEditing.current && !isEditing) button.current?.focus();
    wasEditing.current = isEditing;
  }, [isEditing]);

  if (isEditing) {
    return (
      <SettingsRow className={styles.linkRow} data-editing>
        <LinkEditor
          member={member}
          field={field}
          link={link}
          label={label}
          onDone={() => setEditing(false)}
        />
      </SettingsRow>
    );
  }

  const Icon = LINK_ICONS[field];
  const place = link ? shownLink(link) : null;
  return (
    <SettingsRow className={styles.linkRow}>
      <div className={styles.link}>
        <Icon className={styles.linkIcon} aria-hidden="true" />
        <span className={styles.linkLabel}>{label}</span>
        {link && place ? (
          <Link
            key={link}
            className={styles.linkValue}
            aria-label={t('developer.profile.link.open', { label, place })}
            onPress={() => {
              if (checkLink(link).kind === 'keep') void host.openExternal(link);
            }}
          >
            <span className={styles.linkText} title={link}>
              {place}
            </span>
            <ArrowUpRight aria-hidden="true" />
          </Link>
        ) : (
          <span className={styles.linkEmpty}>{t('developer.profile.link.none')}</span>
        )}
        {!isReadOnly && (
          <Button
            ref={button}
            size="small"
            aria-label={t(
              link ? 'developer.profile.link.editNamed' : 'developer.profile.link.addNamed',
              { label },
            )}
            onPress={() => setEditing(true)}
          >
            {link ? t('common.edit') : t('common.add')}
          </Button>
        )}
      </div>
    </SettingsRow>
  );
}
