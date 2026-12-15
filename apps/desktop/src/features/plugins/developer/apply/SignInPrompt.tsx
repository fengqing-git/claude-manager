import { useQueryClient } from '@tanstack/react-query';
import { LogIn } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { queryKeys } from '@/ipc/queryKeys';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { devKeys } from '../devKeys';
import styles from './Apply.module.css';

/**
 * Everything on this page follows the member signed in. Signing in happens at the app's own
 * gate, which comes back as soon as the background service says no one is; this asks it again.
 */
export function SignInPrompt() {
  const { t } = useTranslation();
  const cache = useQueryClient();
  const [isChecking, setChecking] = useState(false);

  const check = async () => {
    setChecking(true);
    try {
      await Promise.all([
        cache.refetchQueries({ queryKey: queryKeys.auth, exact: true }),
        cache.refetchQueries({ queryKey: devKeys.status, exact: true }),
      ]);
    } finally {
      setChecking(false);
    }
  };

  return (
    <SettingsGroup>
      <SettingsRow>
        <EmptyState
          className={styles.empty}
          icon={<LogIn />}
          title={t('developer.signedOut.title')}
          description={t('developer.signedOut.description')}
          actions={
            <Button size="small" isPending={isChecking} onPress={() => void check()}>
              {t('errorAction.retry')}
            </Button>
          }
        />
      </SettingsRow>
    </SettingsGroup>
  );
}
