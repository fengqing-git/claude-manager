import { FolderOpen, GitBranch, Plus, Sparkle, SquareTerminal } from 'lucide-react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { SHORTCUTS } from '@/app/shortcuts';
import { isCopyBlocked } from '@/features/accounts/copyRestriction';
import { useOpenTab } from '@/features/workspace/useOpenTab';
import type { InstanceView } from '@/ipc/types';
import { baseName, parentPath, tildePath } from '@/lib/paths';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem, MenuSection, MenuSeparator } from '@/ui/Menu';

/** The ＋ button: Claude or shell tab, a worktree, another folder, or a recent one. */
export function NewTabMenu({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const tabs = useOpenTab(view);
  const recent = tabs.recentFolders.slice(0, 5);
  // A blocked copy can't start, so nothing opens in it; the workspace says why.
  if (isCopyBlocked(view.status)) {
    return (
      <IconButton label={t('workspace.copyBlockedNote')} icon={<Plus />} size="small" isDisabled />
    );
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
            detail={t('tabs.thisComputer')}
            onAction={() => tabs.openDefault('claude')}
          >
            {t('tabs.newClaudeTab')}
          </MenuItem>
          <MenuItem id="claudeWorktree" icon={<GitBranch />} onAction={tabs.openWorktree}>
            {t('tabs.newClaudeWorktreeTab')}
          </MenuItem>
          <MenuItem
            id="shell"
            icon={<SquareTerminal />}
            shortcut={SHORTCUTS.shellTab.display}
            // A shell, like a worktree, goes to the last project rather than "This computer".
            detail={tabs.defaultFolder ? tildePath(tabs.defaultFolder) : undefined}
            onAction={() => tabs.openDefault('shell')}
          >
            {t('tabs.newShellTab')}
          </MenuItem>
        </MenuSection>
        <MenuSeparator />
        <MenuSection>
          <MenuItem
            id="choose"
            icon={<FolderOpen />}
            onAction={() => void tabs.chooseFolder('claude')}
          >
            {t('tabs.chooseFolder')}
          </MenuItem>
          <MenuItem id="worktrees" icon={<GitBranch />} onAction={tabs.showWorktrees}>
            {t('tabs.worktrees')}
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
