import { Copy, DatabaseBackup, MessageSquareText } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useServiceRecovery } from '@/features/auth/useServiceRecovery';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import styles from './CrewUnreadable.module.css';

const nothing = () => {};

/**
 * In the page's place while the daemon could not read (or take over) what it keeps of 協作: that
 * nothing was lost and nothing runs, that it tries again as it starts next, and who to tell.
 */
export function CrewUnreadable() {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const recovery = useServiceRecovery(nothing);
  return (
    <div className={styles.unreadable} role="alert">
      <EmptyState
        icon={<DatabaseBackup />}
        title={t('crew.unreadable.title')}
        description={t('crew.unreadable.body')}
        actions={
          <>
            <Button
              icon={<Copy />}
              isPending={recovery.isCopying}
              onPress={() => void recovery.copyDiagnostics()}
            >
              {t('authGate.recovery.copyDiagnostics')}
            </Button>
            <Button
              variant="primary"
              icon={<MessageSquareText />}
              onPress={() => dialogs.open({ kind: 'feedback' })}
            >
              {t('crew.unreadable.tell')}
            </Button>
          </>
        }
        footnote={t('crew.unreadable.again')}
      />
    </div>
  );
}
