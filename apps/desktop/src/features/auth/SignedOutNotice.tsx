import { LogOut } from 'lucide-react';
import { useId } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import type { SignInEnded } from '@/ipc/types';
import styles from './SignedOutNotice.module.css';

/**
 * Why the server ended this computer's sign-in, and that the phones paired with it went with it:
 * after signing in again they are added again in Settings › Phones. A suspended membership has
 * no way back here, so it names no next step.
 */
export function SignedOutNotice({ ended }: { ended: SignInEnded }) {
  const { t } = useTranslation();
  const titleId = useId();
  const hasPhones = ended.phones > 0;
  return (
    <section className={styles.notice} aria-labelledby={titleId}>
      <LogOut className={styles.icon} aria-hidden="true" />
      <div className={styles.text}>
        <h2 id={titleId} className={styles.title}>
          {t('signIn.ended.title')}
        </h2>
        <p>{t(`signIn.ended.reason.${ended.reason}`)}</p>
        {hasPhones && <p>{t('signIn.ended.phones', { count: ended.phones })}</p>}
        {hasPhones && ended.reason !== 'banned' && (
          <p className={styles.next}>
            <Trans
              i18nKey="signIn.ended.phonesNext"
              components={{ path: <span className={styles.path} /> }}
            />
          </p>
        )}
      </div>
    </section>
  );
}
