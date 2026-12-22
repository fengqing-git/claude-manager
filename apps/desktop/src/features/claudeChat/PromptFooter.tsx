import { useEffect, useRef } from 'react';
import { BuildPlacePicker } from './BuildPlacePicker';
import type { Draft } from './branch/branchActions';
import { useChatStore } from './chatStore';
import { EnginePicker } from './engine/EnginePicker';
import { FixedControls } from './FixedControls';
import { FolderChip } from './folder/FolderChip';
import { isShown } from './kit/isShown';
import { ModelPicker } from './ModelPicker';
import { ModePicker } from './ModePicker';
import styles from './PromptFooter.module.css';
import { useTabPlugin } from './pluginChat';
import { UsageMeter } from './UsageMeter';
import { WorktreeControl } from './worktree/WorktreeControl';

export type FooterPanel =
  | 'build'
  | 'engine'
  | 'folder'
  | 'mode'
  | 'model'
  | 'usage'
  | 'worktree'
  | null;

const SHORTCUTS: Readonly<Record<string, FooterPanel>> = { KeyM: 'mode', KeyI: 'model' };

/**
 * Under the message box, outside it: the folder, the worktree and where builds run on the left;
 * model and effort, the permission mode and usage on the right. One of their panels is open at
 * a time. A conversation a plugin opened keeps its model, effort and mode: they only show.
 */
export function PromptFooter({
  tabId,
  panel,
  onPanelChange,
  readDraft,
}: {
  tabId: string;
  panel: FooterPanel;
  onPanelChange: (panel: FooterPanel) => void;
  readDraft: () => Draft | null;
}) {
  const footer = useRef<HTMLDivElement>(null);
  const isPluginChat = useTabPlugin(tabId) !== null;

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || !event.shiftKey || event.altKey) return;
      const target = SHORTCUTS[event.code];
      if (!target || !isShown(footer.current)) return;
      event.preventDefault();
      // A mode not known yet shows no menu, and none may open by itself once it is.
      const isModeKnown = useChatStore.getState().chats[tabId]?.isModeKnown !== false;
      if (target !== 'mode' || isModeKnown) onPanelChange(target);
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [onPanelChange, tabId]);

  const panelProps = (name: Exclude<FooterPanel, null>) => ({
    isOpen: panel === name,
    onOpenChange: (isOpen: boolean) => onPanelChange(isOpen ? name : null),
  });
  return (
    <div ref={footer} className={styles.footer}>
      <div className={styles.left}>
        <FolderChip tabId={tabId} readDraft={readDraft} {...panelProps('folder')} />
        <WorktreeControl tabId={tabId} {...panelProps('worktree')} />
        <BuildPlacePicker tabId={tabId} {...panelProps('build')} />
      </div>
      <div className={styles.right}>
        <EnginePicker tabId={tabId} {...panelProps('engine')} />
        {isPluginChat ? (
          <FixedControls tabId={tabId} />
        ) : (
          <>
            <ModelPicker tabId={tabId} {...panelProps('model')} />
            <ModePicker tabId={tabId} {...panelProps('mode')} />
          </>
        )}
        <UsageMeter tabId={tabId} {...panelProps('usage')} />
      </div>
    </div>
  );
}
