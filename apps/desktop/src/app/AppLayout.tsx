import { Outlet } from '@tanstack/react-router';
import { type CSSProperties, useState } from 'react';
import { useDiskMoveToasts } from '@/features/accounts/disk/useDiskMoveToasts';
import { useCarryProxyFollowing } from '@/features/accounts/useCarryProxyFollowing';
import { useProxyRegionNotices } from '@/features/accounts/useProxyRegionNotices';
import { ConversationSyncNotice } from '@/features/conversations/ConversationSyncNotice';
import { useCrewAttention } from '@/features/crew/attention/useCrewAttention';
import { useDeskSight } from '@/features/deskNotices/useDeskSight';
import { useClaudeReportToasts } from '@/features/feedback/useClaudeReportToasts';
import { useFollowPhoneTerminals } from '@/features/phoneRemote/phonesAtTerminal';
import { usePluginOpenRequests } from '@/features/plugins/frame/useOpenRequests';
import { useOrphanTabs } from '@/features/terminal/useOrphanTabs';
import { VoiceWindow } from '@/features/voice/VoiceWindow';
import { WallpaperLayer } from '@/features/wallpaper/WallpaperLayer';
import styles from './AppLayout.module.css';
import { Banners } from './Banners';
import { Sidebar } from './Sidebar';
import { SidebarResizer } from './SidebarResizer';
import { SIDEBAR_ID, SidebarToggle } from './SidebarToggle';
import type { SidebarSize } from './sidebarSize';
import { PageTrafficLights } from './TrafficLights';
import { SIDEBAR_WIDTHS, setUiPreferences, useUiPreferences } from './uiPreferences';
import { useGlobalShortcuts } from './useGlobalShortcuts';
import { useKeepLastPlace } from './useKeepLastPlace';
import { useNoticeToasts } from './useNoticeToasts';
import { useOnboardingRedirect } from './useOnboardingRedirect';
import { usePageFocus } from './usePageFocus';
import { useStatusAnnouncements } from './useStatusAnnouncements';

/**
 * The main window: the sidebar along its left edge and the current page beside it. Hidden,
 * the sidebar leaves its toggle on the window buttons' line and the page takes the window.
 */
export function AppLayout() {
  usePageFocus();
  useGlobalShortcuts();
  useStatusAnnouncements();
  useNoticeToasts();
  useClaudeReportToasts();
  useDiskMoveToasts();
  useOnboardingRedirect();
  useOrphanTabs();
  useKeepLastPlace();
  useCrewAttention();
  useDeskSight();
  useCarryProxyFollowing();
  useProxyRegionNotices();
  useFollowPhoneTerminals();
  usePluginOpenRequests();
  const { sidebarCollapsed, sidebarWidth } = useUiPreferences();
  // While the edge is dragged the sidebar follows it; the preference changes on release.
  const [preview, setPreview] = useState<SidebarSize | null>(null);
  const size = preview ?? {
    width: sidebarWidth ?? SIDEBAR_WIDTHS.default,
    collapsed: sidebarCollapsed,
  };
  const isResizing = preview !== null;
  return (
    <div
      className={styles.window}
      data-sidebar-hidden={size.collapsed || undefined}
      style={{ '--sidebar-width': `${size.width}px` } as CSSProperties}
    >
      <WallpaperLayer />
      <PageTrafficLights />
      <Sidebar isHidden={size.collapsed} isResizing={isResizing} />
      {/* Hidden, the sidebar has no edge to drag; one drag may still hide it and bring it back. */}
      {(!size.collapsed || isResizing) && (
        <SidebarResizer
          size={size}
          controls={SIDEBAR_ID}
          isResizing={isResizing}
          onPreview={setPreview}
          onChange={(next, width) =>
            setUiPreferences({ sidebarCollapsed: next.collapsed, sidebarWidth: width })
          }
        />
      )}
      <div
        className={styles.showToggle}
        data-active={size.collapsed || undefined}
        inert={!size.collapsed}
      >
        <SidebarToggle isHidden />
      </div>
      <div className={styles.column}>
        <Banners />
        <main id="main" className={styles.main}>
          <Outlet />
        </main>
      </div>
      <ConversationSyncNotice />
      <VoiceWindow />
    </div>
  );
}
