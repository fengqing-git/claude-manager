import { ArrowUpRight, CircleCheck, Download, Puzzle } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AccountBrowserNotice } from '@/features/accounts/browser/AccountBrowserStatus';
import { browserIsUnavailable } from '@/features/accounts/browser/browserText';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { isOpenElsewhere } from '@/ipc/desktopApp';
import { toApiError } from '@/ipc/errors';
import type { InstanceId } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import sections from '../sections.module.css';
import styles from './launchOptions.module.css';
import { useClaudeExtension } from './useClaudeExtension';

const STEPS = [
  'accountSettings.launchOptions.extension.stepAdd',
  'accountSettings.launchOptions.extension.stepSignIn',
] as const;

/**
 * Claude in Chrome works through the Claude extension in the account's own browser: whether it
 * is there, and how to add it. Shown whether or not the option is on, so it can be set up first.
 */
export function ChromeExtensionPanel({ instance, isOn }: { instance: InstanceId; isOn: boolean }) {
  const { t } = useTranslation();
  const { isInstalled, isChecked, install } = useClaudeExtension(instance);
  const announcement = useChangeAnnouncement(isInstalled);
  const unavailable = install.data && browserIsUnavailable(install.data) ? install.data : null;
  const isWaiting = install.isSuccess && !unavailable && isInstalled !== true;
  const openStore = () => install.mutate();

  return (
    <div className={styles.extension}>
      <div className={styles.extensionHead}>
        <span className={styles.extensionTitle}>
          <Puzzle aria-hidden="true" />
          {t('accountSettings.launchOptions.extension.title')}
        </span>
        {isInstalled === true && (
          <span className={styles.extensionState} data-tone="ok">
            <CircleCheck aria-hidden="true" />
            {t('accountSettings.launchOptions.extension.installed')}
          </span>
        )}
        {isInstalled === false && (
          <span className={styles.extensionState}>
            {t('accountSettings.launchOptions.extension.notInstalled')}
          </span>
        )}
      </div>
      {isInstalled === true && (
        <p className={styles.extensionNote}>
          {t('accountSettings.launchOptions.extension.signIn')}{' '}
          <Link
            className={classNames(sections.link, styles.storeLink)}
            isDisabled={install.isPending}
            onPress={openStore}
          >
            {t('accountSettings.launchOptions.extension.openStore')}
            <ArrowUpRight aria-hidden="true" />
          </Link>
        </p>
      )}
      {isInstalled !== true && isChecked && (
        <>
          <Button
            size="small"
            variant={isOn ? 'primary' : 'secondary'}
            icon={<Download />}
            isPending={install.isPending}
            onPress={openStore}
          >
            {t('accountSettings.launchOptions.extension.install')}
          </Button>
          <ol
            className={styles.steps}
            aria-label={t('accountSettings.launchOptions.extension.steps')}
          >
            {STEPS.map((step, index) => (
              <li key={step} className={styles.step}>
                <span className={styles.stepNumber} aria-hidden="true">
                  {index + 1}
                </span>
                <span>{t(step)}</span>
              </li>
            ))}
          </ol>
          {isWaiting && (
            <p className={styles.extensionNote}>
              {t('accountSettings.launchOptions.extension.returnHint')}
            </p>
          )}
        </>
      )}
      {install.error && !isOpenElsewhere(install.error) && (
        <ErrorNotice
          error={toApiError(install.error)}
          instanceId={instance}
          className={styles.extensionError}
        />
      )}
      {unavailable && <AccountBrowserNotice status={unavailable} />}
      <div className="visually-hidden" role="status" aria-live="polite">
        {announcement}
      </div>
    </div>
  );
}

/** Words for a screen reader when the extension comes or goes, never for the first reading. */
function useChangeAnnouncement(isInstalled: boolean | null): string {
  const { t } = useTranslation();
  const [message, setMessage] = useState('');
  const previous = useRef<boolean | null>(null);
  useEffect(() => {
    if (isInstalled === null) return;
    if (previous.current !== null && previous.current !== isInstalled) {
      setMessage(
        t(
          isInstalled
            ? 'accountSettings.launchOptions.extension.nowInstalled'
            : 'accountSettings.launchOptions.extension.nowMissing',
        ),
      );
    }
    previous.current = isInstalled;
  }, [isInstalled, t]);
  return message;
}
