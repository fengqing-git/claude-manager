import { PanelLeft } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { IconButton } from '@/ui/IconButton';
import { SHORTCUTS } from './shortcuts';
import { setUiPreferences } from './uiPreferences';

export const SIDEBAR_ID = 'sidebar';
/** The toggle in the sidebar's corner, and the one beside the window buttons while it hides. */
const HIDE_ID = 'sidebar-hide';
const SHOW_ID = 'sidebar-show';

/** Moves focus once the next frame has drawn, so the element is in reach by then. */
export function focusSidebarToggle(isHidden: boolean): void {
  requestAnimationFrame(() => document.getElementById(isHidden ? SHOW_ID : HIDE_ID)?.focus());
}

/**
 * Hides or shows the sidebar. Focus inside what goes away moves to the toggle that brings it
 * back, so the keyboard never ends up nowhere.
 */
export function setSidebarHidden(isHidden: boolean): void {
  const leaving = document.getElementById(isHidden ? SIDEBAR_ID : SHOW_ID);
  const hadFocus = leaving?.contains(document.activeElement) ?? false;
  setUiPreferences({ sidebarCollapsed: isHidden });
  if (hadFocus) focusSidebarToggle(isHidden);
}

export function SidebarToggle({
  isHidden,
  className,
}: {
  /** The sidebar is hidden, so this one shows it. */
  isHidden: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <IconButton
      id={isHidden ? SHOW_ID : HIDE_ID}
      className={className}
      label={t(isHidden ? 'nav.showSidebar' : 'nav.hideSidebar')}
      shortcut={SHORTCUTS.sidebar.display}
      icon={<PanelLeft />}
      size="small"
      tooltipPlacement="bottom"
      aria-expanded={!isHidden}
      aria-controls={SIDEBAR_ID}
      onPress={() => setSidebarHidden(!isHidden)}
    />
  );
}
