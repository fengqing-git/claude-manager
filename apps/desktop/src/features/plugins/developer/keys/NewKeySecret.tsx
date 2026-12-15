import { Ban, CircleCheck, EyeOff } from 'lucide-react';
import { useId } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import type { CreatedDeveloperKey } from '@/ipc/types';
import { formatDate } from '@/lib/format';
import { useFormat } from '@/lib/useFormat';
import { CopyButton } from '@/ui/CopyButton';
import { classNames } from '@/ui/classNames';
import { InlineError } from '@/ui/InlineError';
import styles from './CreateKeySheet.module.css';
import { useKeyText } from './useKeyText';

/**
 * The new key, once: to copy, with what it may do and until when, that it won't be shown again,
 * and where it belongs. Nothing here keeps it; the sheet's state is the only place it is.
 */
export function NewKeySecret({ created }: { created: CreatedDeveloperKey }) {
  const { t } = useTranslation();
  const host = useHost();
  const format = useFormat();
  const text = useKeyText();
  const labelId = useId();
  const { key, secret } = created;
  const about = [
    key.name,
    text.scopes(key.scopes),
    t('developer.keys.expiresOn', { date: formatDate(key.expiresAt, format.locale) }),
  ].join(' · ');

  return (
    <div className={styles.created}>
      <section className={styles.secretBlock} aria-labelledby={labelId}>
        <h3 id={labelId} className={styles.label}>
          {t('developer.keys.secret.label')}
        </h3>
        <div className={styles.secretBox}>
          <code className={classNames(styles.secret, 'selectable')} data-secret>
            {secret}
          </code>
          <CopyButton
            showLabel
            label={t('developer.keys.secret.copy')}
            onCopy={() => host.copyText(secret)}
            autoFocus
          />
        </div>
        <p className={styles.about} title={about}>
          {about}
        </p>
      </section>
      <InlineError
        tone="warn"
        icon={<EyeOff />}
        title={t('developer.keys.secret.onceTitle')}
        hint={t('developer.keys.secret.onceHint')}
      />
      <ul className={styles.rules}>
        <li data-kind="do">
          <CircleCheck aria-hidden="true" />
          <span>{t('developer.keys.secret.where')}</span>
        </li>
        <li data-kind="dont">
          <Ban aria-hidden="true" />
          <span>
            <Trans i18nKey="developer.keys.secret.notProject" components={{ code: <code /> }} />
          </span>
        </li>
      </ul>
    </div>
  );
}
