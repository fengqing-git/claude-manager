import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useFormat } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import { SettingsRow } from '@/ui/SettingsGroup';
import shared from '../settings.module.css';
import styles from './CrossAccountSettings.module.css';
import type { OrganizationLogin } from './organizations';

/** The accounts signed in as one email, under it; `title` takes the first line instead. */
export function LoginRow({
  login,
  title,
  isMuted = false,
}: {
  login: OrganizationLogin;
  title?: string;
  isMuted?: boolean;
}) {
  const format = useFormat();
  const [first] = login.accounts;
  const names = format.list(login.accounts.map((account) => account.name));
  return (
    <SettingsRow
      label={
        <div className={classNames(shared.accountLabel, isMuted && styles.muted)}>
          {first && <AccountAvatar instance={first} size="medium" />}
          <div className={styles.login}>
            <span className={classNames(shared.accountName, styles.name)}>{title ?? names}</span>
            <span className={styles.email}>
              {title ? `${names} · ${login.email}` : login.email}
            </span>
          </div>
        </div>
      }
    />
  );
}
