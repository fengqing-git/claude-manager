import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { SignOutDialog } from '@/features/auth/SignOutDialog';
import { useAuthStatus, useSignInOptions } from '@/ipc/queries';
import { Button } from '@/ui/Button';
import common from '../settings.module.css';
import styles from './AccountSettings.module.css';
import { LinkedAccountsGroup } from './LinkedAccountsGroup';
import { PasskeysGroup } from './PasskeysGroup';
import { ProfileGroup } from './ProfileGroup';

/** 「會員」: who is signed in, how they sign in, and signing out. */
export function AccountSettings() {
  const { t } = useTranslation();
  const { data: status } = useAuthStatus();
  const options = useSignInOptions(status?.user !== undefined);
  const [isSigningOut, setSigningOut] = useState(false);
  if (!status?.user) return null;
  return (
    <div className={common.stack}>
      <ProfileGroup user={status.user} />
      <PasskeysGroup isOffered={options.data?.methods.passkey === true} />
      <LinkedAccountsGroup />
      <div className={styles.signOut}>
        <Button onPress={() => setSigningOut(true)}>{t('signOut.button')}</Button>
      </div>
      {isSigningOut && <SignOutDialog isOpen onOpenChange={setSigningOut} />}
    </div>
  );
}
