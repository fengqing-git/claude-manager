import { Archive, ArchiveRestore, PackageOpen } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { ImportAccountArchiveSheet } from '@/features/accounts/transfer/ImportAccountArchiveSheet';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { CreateBackupSheet } from '../CreateBackupSheet';
import styles from './settings.module.css';

export function BackupSettings() {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const [creating, setCreating] = useState(false);
  const [importing, setImporting] = useState(false);
  return (
    <div className={styles.stack}>
      <SettingsGroup>
        <SettingsRow
          label={t('settings.backup.createRow')}
          description={t('settings.backup.createRowDescription')}
        >
          <Button size="small" icon={<Archive />} onPress={() => setCreating(true)}>
            {t('settings.backup.create')}
          </Button>
        </SettingsRow>
        <SettingsRow label={t('settings.backup.restoreRow')}>
          <Button
            size="small"
            icon={<ArchiveRestore />}
            onPress={() => dialogs.open({ kind: 'restoreBackup' })}
          >
            {t('settings.backup.restore')}
          </Button>
        </SettingsRow>
      </SettingsGroup>
      <SettingsGroup>
        <SettingsRow
          label={t('settings.backup.importRow')}
          description={t('settings.backup.importRowDescription')}
        >
          <Button size="small" icon={<PackageOpen />} onPress={() => setImporting(true)}>
            {t('settings.backup.import')}
          </Button>
        </SettingsRow>
      </SettingsGroup>
      {creating && <CreateBackupSheet isOpen onOpenChange={setCreating} />}
      {importing && <ImportAccountArchiveSheet isOpen onOpenChange={setImporting} />}
    </div>
  );
}
