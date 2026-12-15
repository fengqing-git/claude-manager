import { FolderCode, Replace } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { AccountPicker } from '@/features/store/install/AccountPicker';
import sheet from '@/features/store/install/InstallSheet.module.css';
import { Done } from '@/features/store/install/InstallStates';
import { AbilityList } from '@/features/store/parts/AbilityList';
import { PluginIcon } from '@/features/store/parts/PluginIcon';
import { useStoreFormat } from '@/features/store/parts/useStoreFormat';
import { toApiError } from '@/ipc/errors';
import { useInstances } from '@/ipc/queries';
import type { DevPreview, DevStatus } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { DevBadge } from './DevBadge';
import styles from './DevInstallSheet.module.css';
import { useDevInstall } from './useDevActions';

export interface DevInstallSheetProps extends ModalProps {
  preview: DevPreview;
  status: DevStatus;
}

/**
 * The store's install panel for a plugin built from a folder: what it will be able to do and,
 * for an account plugin loaded the first time, which accounts. 「開發中」 stands where the
 * developer's badge does, the default icon where its icon would be, and the folder where the
 * store's signature line is.
 */
export function DevInstallSheet({ preview, status, isOpen, onOpenChange }: DevInstallSheetProps) {
  const { t } = useTranslation();
  const format = useStoreFormat();
  const install = useDevInstall();
  const { data: instances } = useInstances();
  const accounts = instances ?? [];
  const [picked, setPicked] = useState<string[] | null>(null);
  const hintId = useId();
  const plan = preview.plugin;
  // Loaded before, it keeps its accounts.
  const isLoaded = status.plugins.some((plugin) => plugin.id === plan.id);
  const needsAccounts = plan.kind === 'account' && !isLoaded;
  const chosen = picked ?? (accounts.length === 1 ? [accounts[0]?.instance.id ?? ''] : []);
  const isMissingAccounts = needsAccounts && chosen.length === 0;
  const installError = install.error ? toApiError(install.error) : null;
  const phase = install.isPending
    ? 'installing'
    : install.isSuccess
      ? 'done'
      : installError
        ? 'failed'
        : 'ready';
  const confirm = () =>
    install.mutate({ package: plan.package, accounts: needsAccounts ? chosen : [] });

  return (
    <Sheet
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      size="medium"
      isDismissable={phase !== 'installing'}
      leading={
        <PluginIcon
          path={null}
          name={plan.name}
          slug={plan.slug}
          size={48}
          className={sheet.icon}
        />
      }
      title={
        <span className={sheet.titleText}>{t('store.install.title', { name: plan.name })}</span>
      }
      description={
        <span className={sheet.by}>
          {plan.publisher && <span className={sheet.publisher}>{plan.publisher}</span>}
          <DevBadge isTabbable />
          <span className={sheet.version}>
            · {t('store.install.version', { version: plan.version })}
          </span>
        </span>
      }
      footer={(close) => {
        switch (phase) {
          case 'ready':
            return (
              <>
                <span key="note" className={sheet.note} data-hint={isMissingAccounts || undefined}>
                  <span id={hintId} role="status">
                    {isMissingAccounts ? t('store.install.pickAccounts') : null}
                  </span>
                  {!isMissingAccounts && t('developer.install.removeLater')}
                </span>
                <Button key="cancel" onPress={close}>
                  {t('common.cancel')}
                </Button>
                <Button
                  key="install"
                  variant="primary"
                  className={sheet.primary}
                  isDisabled={isMissingAccounts}
                  aria-describedby={isMissingAccounts ? hintId : undefined}
                  onPress={confirm}
                >
                  {needsAccounts && chosen.length > 0
                    ? t('store.install.installTo', { count: chosen.length })
                    : t('store.install.install')}
                </Button>
              </>
            );
          case 'installing':
            return null;
          case 'done':
            return (
              <Button
                key="finish"
                variant="primary"
                className={sheet.primary}
                autoFocus
                onPress={close}
              >
                {t('store.install.finish')}
              </Button>
            );
          default:
            return (
              <Button key="close" autoFocus onPress={close}>
                {t('common.close')}
              </Button>
            );
        }
      }}
    >
      <div className={sheet.body}>
        {phase === 'ready' && (
          <>
            {preview.replaces && (
              <p className={styles.replaces}>
                <Replace aria-hidden="true" />
                <span>
                  {t('developer.install.replaces', { folder: tildePath(preview.replaces) })}
                </span>
              </p>
            )}
            <div className={sheet.section}>
              <p className={sheet.lead}>{t('store.install.lead')}</p>
              <AbilityList abilities={plan.abilities} variant="panel" />
            </div>
            {needsAccounts && (
              <AccountPicker accounts={accounts} value={chosen} onChange={setPicked} />
            )}
            <p className={styles.source}>
              <FolderCode aria-hidden="true" />
              <span className={styles.folder} title={preview.folder}>
                {tildePath(preview.folder)}
              </span>
              <span className={styles.size}>· {format.bytes(plan.size)}</span>
            </p>
          </>
        )}
        {phase === 'installing' && (
          <div className={styles.installing} role="status">
            <Spinner size="small" />
            <span>{t('developer.install.installing')}</span>
          </div>
        )}
        {phase === 'done' && (
          <Done name={plan.name} accounts={needsAccounts ? chosen.length : null} />
        )}
        {phase === 'failed' && installError && (
          <ErrorNotice
            error={installError}
            title={t('store.install.failed', { name: plan.name })}
            retry={confirm}
          />
        )}
      </div>
    </Sheet>
  );
}
