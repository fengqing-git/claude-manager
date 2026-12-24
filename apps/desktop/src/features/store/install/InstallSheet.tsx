import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { keptFolders, opensChats, pickableFolders } from '@/features/plugins/folders/pluginFolders';
import { toApiError } from '@/ipc/errors';
import { useFolders, useInstances } from '@/ipc/queries';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { Sheet } from '@/ui/Sheet';
import { useSettledPress } from '@/ui/useSettledPress';
import { DeveloperBadge } from '../badges';
import { useInstallFlow } from '../data/useInstallFlow';
import { useStoreStatus } from '../data/useStoreStatus';
import { AbilityList } from '../parts/AbilityList';
import { PluginIcon } from '../parts/PluginIcon';
import type { PluginPreview } from '../types';
import { AccountPicker } from './AccountPicker';
import { FolderPicker } from './FolderPicker';
import styles from './InstallSheet.module.css';
import { Done, Preparing, Progress, Trust, type Unable, UnableNote } from './InstallStates';

export interface InstallSheetProps {
  slug: string;
  /** The name the list showed, until the checked document answers. */
  name: string;
  /** The icon the list showed, likewise. */
  icon?: string | null;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}

const NOT_INSTALLABLE: Unable = { kind: 'notInstallable' };

function unableOf(plan: PluginPreview, isInstallable: boolean): Unable | null {
  if (plan.blocked) return { kind: 'blocked', block: plan.blocked };
  if (plan.support !== 'supported') {
    return { kind: 'support', support: plan.support, minApp: plan.minApp };
  }
  if (!isInstallable) return NOT_INSTALLABLE;
  return null;
}

/**
 * The install panel: what the plugin will be able to do, read from its signed package
 * document rather than its store page, said once in plain sentences, then one button.
 * Account plugins ask which accounts first, and one that opens conversations which shared
 * folders they may read. It installs in view, and can be stopped.
 */
export function InstallSheet({ slug, name, icon = null, isOpen, onOpenChange }: InstallSheetProps) {
  const { t } = useTranslation();
  const flow = useInstallFlow(slug, isOpen, name);
  const status = useStoreStatus();
  const { data: instances } = useInstances();
  const accounts = instances ?? [];
  const [picked, setPicked] = useState<string[] | null>(null);
  const chosen = picked ?? (accounts.length === 1 ? [accounts[0]?.instance.id ?? ''] : []);
  const folderList = useFolders();
  const [pickedFolders, setPickedFolders] = useState<string[]>([]);
  const plan = flow.preview.data;
  const shownName = plan?.name ?? name;
  const previewError = flow.preview.error ? toApiError(flow.preview.error) : null;
  const installError = flow.install.error ? toApiError(flow.install.error) : null;
  const isReplaced = installError?.code === 'conflict';
  const isQuietEnd = installError?.code === 'cancelled' || isReplaced;
  // A build that can't check store packages refuses the preview itself.
  const unable =
    previewError?.code === 'unavailable'
      ? NOT_INSTALLABLE
      : plan
        ? unableOf(plan, status.installable)
        : null;
  const needsAccounts = plan?.kind === 'account';
  const isMissingAccounts = needsAccounts && chosen.length === 0;
  const canInstall = plan !== undefined && unable === null && !isMissingAccounts;
  const hintId = useId();
  const needsFolders = plan !== undefined && opensChats(plan.abilities);
  // Only the folders shared with an account it goes to: one unchecked takes its folders along.
  const pickable =
    plan && folderList.data ? pickableFolders(folderList.data, plan.kind, chosen) : null;
  const folders = needsFolders && pickable ? keptFolders(pickedFolders, pickable) : [];
  const folderError = folderList.error && !folderList.data ? toApiError(folderList.error) : null;
  const install = () => flow.install.mutate({ accounts: chosen, folders });

  const phase = flow.install.isPending
    ? 'installing'
    : flow.install.isSuccess
      ? 'done'
      : installError && !isQuietEnd
        ? 'failed'
        : flow.preview.isFetching
          ? 'preparing'
          : unable
            ? 'unable'
            : previewError
              ? 'previewFailed'
              : plan === undefined
                ? 'preparing'
                : 'ready';
  const isInstalling = phase === 'installing';
  const press = useSettledPress(isInstalling, isInstalling ? () => flow.cancel.mutate() : install);

  // Each step's buttons are new ones (hence the keys), and its main one takes the keyboard
  // from the button that started it, which is gone.
  return (
    <Sheet
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      size="medium"
      isDismissable={!isInstalling}
      leading={
        <PluginIcon
          path={plan?.icon ?? icon}
          name={shownName}
          slug={slug}
          size={48}
          className={styles.icon}
        />
      }
      title={
        <span className={styles.titleText}>{t('store.install.title', { name: shownName })}</span>
      }
      description={
        plan ? (
          <span className={styles.by}>
            {plan.publisher && <span className={styles.publisher}>{plan.publisher}</span>}
            <DeveloperBadge tier={plan.tier} isTabbable />
            <span className={styles.version}>
              · {t('store.install.version', { version: plan.version })}
            </span>
          </span>
        ) : undefined
      }
      footer={(close) => {
        switch (phase) {
          case 'ready':
            return (
              <>
                <span key="note" className={styles.note} data-hint={isMissingAccounts || undefined}>
                  <span id={hintId} role="status">
                    {isMissingAccounts ? t('store.install.pickAccounts') : null}
                  </span>
                  {!isMissingAccounts && t('store.install.removeLater')}
                </span>
                <Button key="cancel" onPress={close}>
                  {t('common.cancel')}
                </Button>
                <Button
                  key="install"
                  variant="primary"
                  className={styles.primary}
                  isDisabled={!canInstall}
                  aria-describedby={isMissingAccounts ? hintId : undefined}
                  autoFocus={isQuietEnd}
                  {...press}
                >
                  {needsAccounts && chosen.length > 0
                    ? t('store.install.installTo', { count: chosen.length })
                    : t('store.install.install')}
                </Button>
              </>
            );
          case 'installing':
            return (
              <Button key="stop" autoFocus isPending={flow.cancel.isPending} {...press}>
                {t('store.install.stop')}
              </Button>
            );
          case 'done':
            return (
              <Button
                key="finish"
                variant="primary"
                className={styles.primary}
                autoFocus
                onPress={close}
              >
                {t('store.install.finish')}
              </Button>
            );
          default:
            return (
              <Button key="close" autoFocus={phase === 'failed'} onPress={close}>
                {t('common.close')}
              </Button>
            );
        }
      }}
    >
      <div className={styles.body}>
        {phase === 'preparing' && <Preparing />}
        {phase === 'previewFailed' && previewError && (
          <ErrorNotice
            error={previewError}
            title={t('store.install.previewFailed')}
            retry={() => void flow.preview.refetch()}
          />
        )}
        {phase === 'unable' && unable && <UnableNote unable={unable} />}
        {phase === 'ready' && plan && (
          <>
            {isReplaced && (
              <InlineError
                tone="warn"
                title={t('store.install.replaced')}
                hint={t('store.install.replacedHint')}
              />
            )}
            <div className={styles.section}>
              <p className={styles.lead}>{t('store.install.lead')}</p>
              <AbilityList abilities={plan.abilities} variant="panel" />
            </div>
            {needsAccounts && (
              <AccountPicker accounts={accounts} value={chosen} onChange={setPicked} />
            )}
            {needsFolders && (
              <FolderPicker
                folders={pickable}
                error={folderError}
                onRetry={() => void folderList.refetch()}
                value={folders}
                onChange={setPickedFolders}
                isWaitingForAccounts={needsAccounts && chosen.length === 0}
              />
            )}
            <Trust size={plan.size} />
          </>
        )}
        {phase === 'installing' && <Progress progress={flow.progress} />}
        {phase === 'done' && (
          <Done name={shownName} accounts={needsAccounts ? chosen.length : null} />
        )}
        {phase === 'failed' && installError && (
          <ErrorNotice
            error={installError}
            title={t('store.install.failed', { name: shownName })}
            retry={install}
          />
        )}
      </div>
    </Sheet>
  );
}
