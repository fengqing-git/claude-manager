import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import {
  CircleAlert,
  CircleCheck,
  Info,
  RefreshCw,
  Stethoscope,
  TriangleAlert,
} from 'lucide-react';
import type { ReactNode } from 'react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { currentLanguage } from '@/i18n';
import { describeCheck } from '@/i18n/checkText';
import { useDaemon, useHost } from '@/ipc/DaemonProvider';
import { useDoctor } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { Check, CheckStatus } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { SettingsRow } from '@/ui/SettingsGroup';
import styles from './DoctorChecks.module.css';

const ICONS: Record<CheckStatus, ReactNode> = {
  ok: <CircleCheck />,
  info: <Info />,
  warning: <TriangleAlert />,
  error: <CircleAlert />,
};

/** Problems first, so they are seen without scrolling. */
const ORDER: CheckStatus[] = ['error', 'warning', 'info'];

/**
 * `system.doctor`, run on request, as rows of the group it sits in: the run button, each
 * problem with its fix, then the passed checks folded into one row.
 */
export function DoctorChecks() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const client = useDaemon();
  const host = useHost();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const [requested, setRequested] = useState(false);
  const [showPassed, setShowPassed] = useState(false);
  const { data: checks, isFetching, refetch } = useDoctor(requested);
  const language = currentLanguage();

  const rerun = () => void queryClient.invalidateQueries({ queryKey: queryKeys.doctor });
  const run = (task: Promise<unknown>) => void task.then(rerun).catch((error) => showError(error));

  const fixFor = (check: Check): ReactNode => {
    switch (`${check.id}.${check.outcome}`) {
      case 'shortcuts.not_installed':
      case 'shortcuts.broken':
        return (
          <Button
            size="small"
            onPress={() => run(client.call('shortcuts.install', { addToPath: false }))}
          >
            {t('settings.commands.install')}
          </Button>
        );
      case 'shortcuts_path.not_on_path':
        return (
          <Button
            size="small"
            onPress={() => run(client.call('shortcuts.install', { addToPath: true }))}
          >
            {t('settings.commands.addToPath')}
          </Button>
        );
      case 'shortcuts.shadowed':
      case 'shortcuts.conflict':
        return (
          <Button
            size="small"
            onPress={() =>
              void navigate({ to: '/settings/$section', params: { section: 'commands' } })
            }
          >
            {t('errorAction.openCommandsSettings')}
          </Button>
        );
      case 'linux_image.missing':
        return (
          <Button
            size="small"
            onPress={() =>
              void navigate({ to: '/settings/$section', params: { section: 'components' } })
            }
          >
            {t('errorAction.openComponents')}
          </Button>
        );
      case 'disk_space.low':
      case 'disk_space.critical':
        return (
          <Button size="small" onPress={() => void host.openSystemSettings('storage')}>
            {t('errorAction.openStorageSettings')}
          </Button>
        );
      case 'disk_location.missing':
      case 'disk_location.denied':
        return (
          <Button size="small" onPress={() => run(client.call('diskLocation.recheck', null))}>
            {t('disks.missing.recheck')}
          </Button>
        );
      default:
        return null;
    }
  };

  const problems = (checks ?? []).filter(
    (check) => check.status === 'warning' || check.status === 'error',
  );
  const summary = checks
    ? problems.length === 0
      ? t('settings.about.allGood')
      : t('settings.about.problems', { count: problems.length })
    : '';
  const flagged = (checks ?? [])
    .filter((check) => check.status !== 'ok')
    .sort((a, b) => ORDER.indexOf(a.status) - ORDER.indexOf(b.status));
  const passed = (checks ?? []).filter((check) => check.status === 'ok');

  const checkRow = (check: Check) => (
    <SettingsRow
      // The same check runs for every place sandboxes are in.
      key={[check.id, check.params?.path].join(' ')}
      className={styles.check}
      label={
        <span className={styles.result} data-status={check.status}>
          <span className={styles.icon} aria-hidden="true">
            {ICONS[check.status]}
          </span>
          <span>
            <span className="visually-hidden">
              {t(`settings.about.checkStatus.${check.status}`)}
            </span>
            {describeCheck(check, language)}
          </span>
        </span>
      }
      description={
        check.fix && check.status !== 'ok' ? (
          <span className={styles.command}>
            {t('settings.about.fixCommand')}
            <code className="selectable">{check.fix}</code>
            <CopyButton size="small" onCopy={() => host.copyText(check.fix ?? '')} />
          </span>
        ) : undefined
      }
    >
      {check.status === 'ok' ? null : fixFor(check)}
    </SettingsRow>
  );

  return (
    <>
      <SettingsRow
        label={
          <>
            {t('settings.about.checks')}
            <span className="visually-hidden" role="status">
              {summary}
            </span>
          </>
        }
        description={
          checks ? (
            <span
              className={styles.summary}
              data-tone={problems.length > 0 ? 'warn' : 'ok'}
              aria-hidden="true"
            >
              {summary}
            </span>
          ) : undefined
        }
      >
        <Button
          size="small"
          icon={checks ? <RefreshCw /> : <Stethoscope />}
          isPending={isFetching}
          onPress={() => (requested ? void refetch() : setRequested(true))}
        >
          {checks ? t('settings.about.runAgain') : t('settings.about.runChecks')}
        </Button>
      </SettingsRow>
      {flagged.map(checkRow)}
      {passed.length > 0 && (
        <SettingsRow
          className={styles.check}
          label={
            <span className={styles.result} data-status="ok">
              <span className={styles.icon} aria-hidden="true">
                {ICONS.ok}
              </span>
              <span>{t('settings.about.passed', { count: passed.length })}</span>
            </span>
          }
        >
          <Button
            size="small"
            variant="plain"
            aria-expanded={showPassed}
            onPress={() => setShowPassed((shown) => !shown)}
          >
            {showPassed ? t('settings.about.hidePassed') : t('settings.about.showPassed')}
          </Button>
        </SettingsRow>
      )}
      {showPassed && passed.map(checkRow)}
    </>
  );
}
