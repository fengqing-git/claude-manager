import { FolderOpen, GitBranch, Laptop, Plus, Sparkle, SquareTerminal, Undo2 } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS } from '@/app/shortcuts';
import { isCopyBlocked } from '@/features/accounts/copyRestriction';
import { useCantStart } from '@/features/accounts/useAccountStatus';
import { projectKey } from '@/features/sidebar/projectPaths';
import { NewTabLabel } from '@/features/workspace/NewTabLabel';
import { useOpenTab } from '@/features/workspace/useOpenTab';
import type { InstanceView } from '@/ipc/types';
import { baseName, parentPath, tildePath } from '@/lib/paths';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem, MenuSection, MenuSeparator } from '@/ui/Menu';

export interface NewTabMenuProps {
  view: InstanceView;
  /** Opens the conversation closed last again; null while there is none. */
  reopen?: (() => void) | null;
}

/**
 * The ＋ button: a Claude or shell tab or a worktree in the current folder, which the first item
 * names, the conversation closed last, then a new one somewhere else: on "This computer", in
 * another folder, or in a recent one.
 */
export function NewTabMenu({ view, reopen = null }: NewTabMenuProps) {
  const { t } = useTranslation();
  const tabs = useOpenTab(view);
  const cantStart = useCantStart(view);
  const { current, defaultFolder } = tabs;
  const project = current.kind === 'project' ? current.path : null;
  // What does not open where the first item does says where it goes.
  const elsewhere = project === null && defaultFolder ? defaultFolder : undefined;
  const recent = tabs.recentFolders
    .filter((path) => project === null || projectKey(path) !== projectKey(project))
    .slice(0, 5);
  // Nothing opens in an account that can't start; the workspace says more.
  if (cantStart) {
    const why = isCopyBlocked(view.status) ? t('workspace.copyBlockedNote') : cantStart;
    return <IconButton label={why} icon={<Plus />} size="small" isDisabled />;
  }
  return (
    <MenuTrigger>
      <IconButton label={t('tabs.newTab')} icon={<Plus />} size="small" />
      <Menu placement="bottom start" aria-label={t('tabs.newTab')}>
        <MenuSection>
          <MenuItem
            id="claude"
            icon={<Sparkle />}
            shortcut={SHORTCUTS.claudeTab.display}
            textValue={t('tabs.newClaudeTab')}
            onAction={() => tabs.openDefault('claude')}
          >
            <NewTabLabel tabs={tabs} folder={project}>
              {t('tabs.newClaudeTab')}
            </NewTabLabel>
          </MenuItem>
          <MenuItem
            id="claudeWorktree"
            icon={<GitBranch />}
            textValue={t('tabs.newClaudeWorktreeTab')}
            onAction={tabs.openWorktree}
          >
            <NewTabLabel tabs={tabs} folder={elsewhere}>
              {t('tabs.newClaudeWorktreeTab')}
            </NewTabLabel>
          </MenuItem>
          <MenuItem
            id="shell"
            icon={<SquareTerminal />}
            shortcut={SHORTCUTS.shellTab.display}
            textValue={t('tabs.newShellTab')}
            onAction={() => tabs.openDefault('shell')}
          >
            <NewTabLabel tabs={tabs} folder={current.kind === 'none' ? elsewhere : undefined}>
              {t('tabs.newShellTab')}
            </NewTabLabel>
          </MenuItem>
          <MenuItem
            id="reopen"
            icon={<Undo2 />}
            shortcut={SHORTCUTS.reopenTab.display}
            textValue={t('tabs.reopenClosed')}
            isDisabled={reopen === null}
            onAction={() => reopen?.()}
          >
            {t('tabs.reopenClosed')}
          </MenuItem>
        </MenuSection>
        <MenuSeparator />
        <MenuSection>
          {project !== null && (
            <MenuItem
              id="thisComputer"
              icon={<Laptop />}
              aria-label={t('tabs.newClaudeTabOnThisComputer')}
              onAction={tabs.openThisComputer}
            >
              {t('tabs.onThisComputer')}
            </MenuItem>
          )}
          <MenuItem
            id="choose"
            icon={<FolderOpen />}
            onAction={() => void tabs.chooseFolder('claude')}
          >
            {t('tabs.chooseFolder')}
          </MenuItem>
          <MenuItem
            id="worktrees"
            icon={<GitBranch />}
            textValue={t('tabs.worktrees')}
            onAction={tabs.showWorktrees}
          >
            <NewTabLabel tabs={tabs} folder={elsewhere}>
              {t('tabs.worktrees')}
            </NewTabLabel>
          </MenuItem>
        </MenuSection>
        {recent.length > 0 && (
          <>
            <MenuSeparator />
            <MenuSection title={t('tabs.recentFolders')}>
              {recent.map((path) => (
                <MenuItem
                  key={path}
                  id={`recent:${path}`}
                  textValue={baseName(path)}
                  detail={tildePath(parentPath(path))}
                  onAction={() => tabs.openIn('claude', path)}
                >
                  {baseName(path)}
                </MenuItem>
              ))}
            </MenuSection>
          </>
        )}
      </Menu>
    </MenuTrigger>
  );
}
