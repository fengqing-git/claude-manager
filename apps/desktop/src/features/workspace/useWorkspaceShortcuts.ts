import { useDialogs } from '@/app/dialogs';
import { SHORTCUTS, tabShortcut, useShortcuts } from '@/app/shortcuts';
import type { useAccountActions } from '@/features/accounts/useAccountActions';
import { requestCloseTab } from '@/features/claudeChat/worktree/worktreeClose';
import { openInOrder, showOpenAt, stepThroughOpen } from '@/features/terminal/conversationSides';
import { isInListField } from '@/features/terminal/listFocus';
import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import { clearTerminal } from '@/features/terminal/terminalRegistry';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { FONT_SIZE } from '@/features/terminal/theme';
import { useUpdatePreferences } from '@/ipc/mutations';
import { usePreferences } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import type { useOpenTab } from './useOpenTab';

interface Options {
  view: InstanceView;
  actions: ReturnType<typeof useAccountActions>;
  tabs: ReturnType<typeof useOpenTab>;
  openFind: () => void;
}

/** Keyboard shortcuts that act on the account and tabs on screen. */
export function useWorkspaceShortcuts({ view, actions, tabs, openFind }: Options): void {
  const dialogs = useDialogs();
  const { data: preferences } = usePreferences();
  const updatePreferences = useUpdatePreferences();
  const { slot, id } = view.instance;
  const openCount = useTerminalStore(() => openInOrder(slot).length);
  const active = useTerminalStore((state) => state.active[slot] ?? null);
  /** Pressed while typing in the list's search, a key that goes to a tab takes the person along. */
  const goingTo = (move: () => void) => () => {
    move();
    const shown = useTerminalStore.getState().active[slot];
    if (shown && isInListField()) requestTerminalFocus(shown);
  };
  const fontSize = preferences?.terminal.fontSize ?? FONT_SIZE.default;
  const setFontSize = (size: number) => {
    const next = Math.min(FONT_SIZE.max, Math.max(FONT_SIZE.min, size));
    if (next !== fontSize) updatePreferences.mutate({ terminal: { fontSize: next } });
  };

  useShortcuts([
    { shortcut: SHORTCUTS.start, run: actions.start },
    { shortcut: SHORTCUTS.stop, run: actions.stop },
    { shortcut: SHORTCUTS.claudeTab, run: () => tabs.openDefault('claude') },
    { shortcut: SHORTCUTS.shellTab, run: () => tabs.openDefault('shell') },
    {
      shortcut: SHORTCUTS.closeTab,
      // A tab whose worktree still holds work asks before it goes.
      run: () => {
        if (active) requestCloseTab(active);
      },
    },
    ...Array.from({ length: Math.min(openCount, 9) }, (_, index) => ({
      shortcut: tabShortcut(index + 1),
      run: goingTo(() => showOpenAt(slot, index)),
    })),
    { shortcut: SHORTCUTS.previousTab, run: goingTo(() => stepThroughOpen(slot, -1)) },
    { shortcut: SHORTCUTS.nextTab, run: goingTo(() => stepThroughOpen(slot, 1)) },
    { shortcut: SHORTCUTS.find, run: () => active && openFind() },
    { shortcut: SHORTCUTS.findNext, run: () => active && openFind() },
    {
      shortcut: SHORTCUTS.clear,
      run: () => {
        if (active) clearTerminal(active);
      },
    },
    { shortcut: SHORTCUTS.fontBigger, run: () => setFontSize(fontSize + 1) },
    { shortcut: SHORTCUTS.fontSmaller, run: () => setFontSize(fontSize - 1) },
    { shortcut: SHORTCUTS.fontReset, run: () => setFontSize(FONT_SIZE.default) },
    {
      shortcut: SHORTCUTS.shareFolder,
      run: () => dialogs.open({ kind: 'shareFolder', instanceIds: [id] }),
    },
  ]);
}
