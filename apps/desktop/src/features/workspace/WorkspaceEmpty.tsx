import { FolderOpen, Laptop, Sparkle } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { useUiPreferences } from '@/app/uiPreferences';
import { isCopyBlocked } from '@/features/accounts/copyRestriction';
import { AccountDesktopNotice } from '@/features/accounts/desktop/AccountDesktopStatus';
import { useAccountDesktop } from '@/features/accounts/desktop/useAccountDesktop';
import { useChosenBoth, useStartChosen } from '@/features/accounts/startChoice/startMemory';
import { desktopInUse } from '@/features/accounts/startChoice/startSides';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import { useCantStart } from '@/features/accounts/useAccountStatus';
import type { InstanceView } from '@/ipc/types';
import { tildePath } from '@/lib/paths';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { DesktopInUseState } from './DesktopInUseState';
import { OneSideTip } from './OneSideTip';
import { useOpenTab } from './useOpenTab';
import styles from './WorkspaceEmpty.module.css';

/**
 * What an account's terminal area shows before anything is open: a conversation on "This
 * computer", which needs no folder, or one in a project folder. An account that can't start (a
 * copy the company keeps stopped here, a disk that is missing, a sandbox being moved) offers
 * neither, since opening one would start it; the notice above says why. While the account is used
 * from 桌面版 it says so instead, unless the person chose to keep both; when 桌面版 failed to open,
 * it says why.
 */
export function WorkspaceEmpty({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const { id } = view.instance;
  const cantStart = useCantStart(view);
  const desktop = useAccountDesktop(id);
  const sides = useBothSides(view);
  const tabs = useOpenTab(view);
  const isBothChosen = useChosenBoth(id);
  const isStartChosen = useStartChosen(id);
  const { oneSideTipDismissed } = useUiPreferences();
  if (!tabs.isReady) return null;
  const { kind } = view.status.state;
  const stopped = kind === 'stopped' || kind === 'failed';
  const project = tabs.current.kind === 'project' ? tabs.current.path : null;

  if (cantStart) {
    return (
      <EmptyState
        icon={<Sparkle />}
        title={t('workspace.emptyTitle')}
        description={
          <span className={styles.line}>
            {isCopyBlocked(view.status) ? t('workspace.copyBlockedNote') : cantStart}
          </span>
        }
        actions={
          kind === 'moving' && (
            <Button onPress={() => dialogs.open({ kind: 'moveDisk', instanceId: id })}>
              {t('disks.move.showProgress')}
            </Button>
          )
        }
      />
    );
  }

  const isDesktopShown = desktop.supported && desktopInUse(desktop.status) && !isBothChosen;
  // Said once, after the person first started the account on one side.
  const isTipShown =
    desktop.supported &&
    !oneSideTipDismissed &&
    isStartChosen &&
    (isDesktopShown || kind === 'running');

  return (
    <>
      <AccountDesktopNotice
        view={view}
        status={desktop.status}
        onRetry={() => sides.beforeDesktop(desktop.open)}
      />
      {isDesktopShown ? (
        <DesktopInUseState view={view} />
      ) : (
        <EmptyState
          icon={<Sparkle />}
          title={t('workspace.emptyTitle')}
          description={
            <span className={styles.line}>
              {project === null ? (
                <span className={styles.folder} title={t('tabs.thisComputerHint')}>
                  <Laptop aria-hidden="true" />
                  <span className={styles.path}>{t('workspace.startsOnThisComputer')}</span>
                </span>
              ) : (
                <span className={styles.folder} title={tildePath(project)}>
                  <FolderOpen aria-hidden="true" />
                  <span className={styles.path}>
                    {t('workspace.startsInFolder', { folder: tabs.nameOf(project) })}
                  </span>
                </span>
              )}
              {stopped && <span className={styles.note}>{t('workspace.autoStart')}</span>}
            </span>
          }
          actions={
            <>
              <Button
                variant="primary"
                icon={<Sparkle />}
                onPress={() => tabs.openDefault('claude')}
              >
                {t('tabs.newClaudeTab')}
              </Button>
              <Button icon={<FolderOpen />} onPress={() => tabs.chooseFolder('claude')}>
                {t('workspace.chooseFolder')}
              </Button>
            </>
          }
        />
      )}
      {isTipShown && <OneSideTip />}
    </>
  );
}
