import { FileText, MessageSquareText, Scale, Trash } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { ClaudeReportsGroup } from '@/features/feedback/ClaudeReportsGroup';
import { useDiagnosticsSummary } from '@/features/feedback/useDiagnosticsSummary';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { UpdateSettingsRow } from '@/features/updates/UpdateSettingsRow';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { useSystemStatus } from '@/ipc/queries';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { showToast } from '@/ui/Toast';
import { openLicenses } from '../licenses';
import { RestartDaemonButton } from '../RestartDaemonButton';
import { DiskUsageGroup } from './DiskUsageGroup';
import { DoctorChecks } from './DoctorChecks';
import { RemoveAllDataDialog } from './RemoveAllDataDialog';
import common from './settings.module.css';

export function AboutSettings() {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const host = useHost();
  const { data: system } = useSystemStatus();
  const isLinked = useLinkedWindow() !== null;
  const [confirmRemove, setConfirmRemove] = useState(false);

  const diagnostics = useDiagnosticsSummary();

  const showLicenses = () => {
    openLicenses(host).catch((error: unknown) => {
      const text = describeError(toApiError(error), currentLanguage());
      showToast({
        title: t('settings.about.licensesFailed'),
        description: text.title,
        tone: 'error',
      });
    });
  };

  return (
    <div className={common.stack}>
      <SettingsGroup>
        <SettingsRow label={t('settings.about.app')}>
          <span className={common.value}>{host.appVersion}</span>
        </SettingsRow>
        {/* A linked window is this computer's app; its own window has its updates and licenses. */}
        {!isLinked && <UpdateSettingsRow />}
        {system && (
          <>
            <SettingsRow label={t('settings.about.daemon')}>
              <span className={common.value}>
                {t('settings.about.daemonVersion', {
                  version: system.daemonVersion,
                  protocol: system.protocol,
                  pid: system.pid,
                })}
              </span>
            </SettingsRow>
            <SettingsRow label={t('settings.about.profile')}>
              <span className={common.value}>
                {system.profile === 'dev'
                  ? t('settings.about.profileDev')
                  : t('settings.about.profileProd')}
              </span>
            </SettingsRow>
          </>
        )}
        {!isLinked && (
          <SettingsRow label={t('settings.about.licenses')}>
            <Button size="small" icon={<Scale />} onPress={showLicenses}>
              {t('settings.about.showLicenses')}
            </Button>
          </SettingsRow>
        )}
      </SettingsGroup>

      <DiskUsageGroup />

      <SettingsGroup title={t('settings.about.diagnostics')}>
        <SettingsRow label={t('settings.about.logs')}>
          <Button size="small" icon={<FileText />} onPress={() => dialogs.open({ kind: 'logs' })}>
            {t('settings.about.showLogs')}
          </Button>
        </SettingsRow>
        <SettingsRow label={t('settings.about.diagnosticInfo')}>
          <CopyButton
            showLabel
            size="small"
            variant="secondary"
            label={t('settings.about.copyDiagnostics')}
            onCopy={async () => {
              await host.copyText(await diagnostics());
              showToast({ title: t('settings.about.copiedDiagnostics'), tone: 'success' });
            }}
          />
        </SettingsRow>
        {/* The other computer's service is restarted there. */}
        {!isLinked && (
          <SettingsRow label={t('settings.about.daemon')}>
            <RestartDaemonButton
              label={(willAsk) =>
                t(willAsk ? 'settings.about.restartDaemonAsk' : 'settings.about.restartDaemon')
              }
            />
          </SettingsRow>
        )}
        <DoctorChecks />
        <SettingsRow
          label={t('settings.about.feedback')}
          description={t('settings.about.feedbackDescription')}
        >
          <Button
            size="small"
            icon={<MessageSquareText />}
            onPress={() => dialogs.open({ kind: 'feedback' })}
          >
            {t('settings.about.feedbackButton')}
          </Button>
        </SettingsRow>
      </SettingsGroup>

      <ClaudeReportsGroup />

      <SettingsGroup>
        <SettingsRow
          label={t('settings.about.removeAllRow')}
          description={t('settings.about.removeAllDescription')}
        >
          <Button
            size="small"
            tone="danger"
            icon={<Trash />}
            onPress={() => setConfirmRemove(true)}
          >
            {t('settings.about.removeAllButton')}
          </Button>
        </SettingsRow>
      </SettingsGroup>

      {confirmRemove && <RemoveAllDataDialog isOpen onOpenChange={setConfirmRemove} />}
    </div>
  );
}
