import { Archive, ArchiveRestore } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useBrowserStatus } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { useGuestBrowser } from '../browser/guestBrowser';
import { isExportRestricted, useCopyRestrictionText } from '../copyRestriction';
import { CreateAccountArchiveSheet } from '../transfer/CreateAccountArchiveSheet';
import { ImportAccountArchiveSheet } from '../transfer/ImportAccountArchiveSheet';
import styles from './sections.module.css';

const IDLE = ['stopped', 'failed'];

export function TransferSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const [exporting, setExporting] = useState(false);
  const [importing, setImporting] = useState(false);
  const browser = useBrowserStatus(view.instance.id);
  const isGuest = useGuestBrowser();
  const restriction = useCopyRestrictionText();
  const browserClosed = browser.data?.state === 'stopped' || browser.data?.state === 'blocked';
  // The company's rule outranks the account's state: stopping it would not help.
  const restricted = isExportRestricted(view.status);
  const ready =
    !restricted &&
    IDLE.includes(view.status.state.kind) &&
    view.status.sessions === 0 &&
    browserClosed;
  return (
    <div className={styles.section}>
      <SettingsGroup>
        <SettingsRow
          label={t('accountTransfer.exportTitle')}
          description={
            restricted
              ? restriction.passage
              : t(
                  ready
                    ? 'accountTransfer.exportHint'
                    : isGuest
                      ? 'accountTransfer.guest.stopFirst'
                      : 'accountTransfer.stopFirst',
                )
          }
        >
          <Button
            size="small"
            icon={<Archive />}
            isDisabled={!ready}
            onPress={() => setExporting(true)}
          >
            {t('accountTransfer.export')}
          </Button>
        </SettingsRow>
        <SettingsRow
          label={t('accountTransfer.importTitle')}
          description={t('accountTransfer.importHint')}
        >
          <Button size="small" icon={<ArchiveRestore />} onPress={() => setImporting(true)}>
            {t('accountTransfer.importEllipsis')}
          </Button>
        </SettingsRow>
      </SettingsGroup>
      {exporting && (
        <CreateAccountArchiveSheet
          isOpen
          onOpenChange={setExporting}
          instanceId={view.instance.id}
        />
      )}
      {importing && <ImportAccountArchiveSheet isOpen onOpenChange={setImporting} />}
    </div>
  );
}
