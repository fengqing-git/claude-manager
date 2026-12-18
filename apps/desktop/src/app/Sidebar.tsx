import { useRouterState } from '@tanstack/react-router';
import { Folder, Handshake, LayoutGrid, Pause, Plug, Plus, Route, Server } from 'lucide-react';
import { useId, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { DeliveryProgress } from '@/features/accounts/delivery/DeliveryProgress';
import { isProxyHidden } from '@/features/accounts/hiddenProxy';
import { useNeedsYouCount } from '@/features/crew/attention/useNeedsYouCount';
import { pluginName } from '@/features/crew/model/plugins';
import { useWhen } from '@/features/crew/useWhen';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import {
  PluginSidebarItems,
  useSidebarPluginPages,
} from '@/features/plugins/frame/PluginSidebarItems';
import { StoreSidebarItem } from '@/features/store/StoreSidebarItem';
import { useCrewPause } from '@/ipc/crewQueries';
import { isFailing } from '@/ipc/proxyChecks';
import { useFolders, useInstances, useProxyReports } from '@/ipc/queries';
import { useListMotion } from '@/lib/motion/useListMotion';
import { isWindows } from '@/lib/platform';
import { IconButton } from '@/ui/IconButton';
import { SidebarItem, SidebarSelection } from '@/ui/SidebarItem';
import { StatusDot } from '@/ui/StatusDot';
import { Tooltip } from '@/ui/Tooltip';
import { AppMark } from './AppMark';
import { useDialogs } from './dialogs';
import styles from './Sidebar.module.css';
import { SidebarAccountItem } from './SidebarAccountItem';
import { SidebarProfileItem } from './SidebarProfileItem';
import { SIDEBAR_ID, SidebarToggle } from './SidebarToggle';
import { SHORTCUTS } from './shortcuts';

function AttentionMark({ label }: { label: string }) {
  return (
    <>
      <StatusDot tone="warn" size="small" />
      <span className="visually-hidden">{label}</span>
    </>
  );
}

/**
 * 協作: how many tasks wait on the person and, while all work is paused, a quiet amber mark that
 * says so from any page.
 */
function CrewItem({ isCurrent }: { isCurrent: boolean }) {
  const { t } = useTranslation();
  const when = useWhen();
  const needsYou = useNeedsYouCount();
  const { data: pause } = useCrewPause();
  const mark = useRef<HTMLSpanElement>(null);
  const isPaused = pause?.paused === true;
  const pausedSince = (since: string) =>
    pause?.plugin
      ? t('crew.sidebar.pausedSinceByPlugin', {
          name: pluginName(t, pause.plugin),
          time: when.clock(since),
        })
      : t('crew.sidebar.pausedSince', { time: when.clock(since) });
  const label = isPaused
    ? needsYou > 0
      ? t('crew.sidebar.pausedNeedsYou', { count: needsYou })
      : t('crew.sidebar.paused')
    : needsYou > 0
      ? t('crew.sidebar.needsYou', { count: needsYou })
      : undefined;
  const trailing =
    isPaused || needsYou > 0 ? (
      <>
        {isPaused && (
          <span ref={mark} className={styles.paused}>
            <Pause aria-hidden="true" />
          </span>
        )}
        {needsYou > 0 && <span className={styles.count}>{needsYou}</span>}
      </>
    ) : undefined;
  return (
    <Tooltip
      content={pause?.since ? pausedSince(pause.since) : t('crew.pause.pill.paused')}
      placement="end"
      triggerRef={mark}
      isDisabled={!isPaused}
    >
      <SidebarItem
        href="/team"
        icon={<Handshake />}
        label={t('nav.team')}
        aria-label={label}
        isCurrent={isCurrent}
        trailing={trailing}
      />
    </Tooltip>
  );
}

export interface SidebarProps {
  /** Hidden: slid out of the window, and out of reach of the keyboard and screen readers. */
  isHidden: boolean;
  /** The edge is being dragged: the width follows the pointer without easing. */
  isResizing?: boolean;
}

/**
 * The window's left edge, as in Finder: accounts, the management pages, and the person at the
 * bottom. Hiding it slides it out; the page takes the whole window.
 */
export function Sidebar({ isHidden, isResizing = false }: SidebarProps) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const navId = useId();
  const accountsHeading = useId();
  const manageHeading = useId();
  const pluginsHeading = useId();
  const pluginPages = useSidebarPluginPages();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  const isLinked = useLinkedWindow() !== null;
  const { data: instances } = useInstances();
  const reports = useProxyReports();
  const { data: folders } = useFolders();
  const accountRows = useListMotion(instances, (view) => view.instance.id);

  // An account's proxy fails its connections now, or failed its last check. The company's
  // proxies aren't on that page, so their trouble shows on the account instead.
  const proxiesNeedAttention = instances?.some(
    (view) =>
      !isProxyHidden(view) &&
      (isFailing(view.status.proxyHealth) ||
        (view.instance.proxyId !== null && isFailing(reports[view.instance.proxyId]?.state))),
  );
  const foldersNeedAttention = folders?.some((folder) => folder.state !== 'ok');
  const attention = <AttentionMark label={t('nav.needsAttention')} />;

  return (
    <div
      id={SIDEBAR_ID}
      className={styles.sidebar}
      data-hidden={isHidden || undefined}
      data-resizing={isResizing || undefined}
      inert={isHidden}
      aria-hidden={isHidden || undefined}
    >
      <div className={styles.panel}>
        <SidebarSelection>
          <div className={styles.titlebar} data-tauri-drag-region>
            {(isWindows() || isLinked) && (
              // No window buttons here on Windows (they sit at the top right) and in a linked
              // window (its strip has them): the app's mark and name, on the rows' lines, so the
              // corner never stands empty.
              <span className={styles.appTitle} aria-hidden="true">
                <AppMark className={styles.appIcon} />
                <span className={styles.appName}>{t('app.name')}</span>
              </span>
            )}
            <SidebarToggle isHidden={false} className={styles.titlebarToggle} />
          </div>
          <nav id={navId} className={styles.nav} aria-label={t('nav.sidebar')}>
            <section className={styles.section} aria-labelledby={accountsHeading}>
              <div className={styles.sectionHeader}>
                <h2 id={accountsHeading} className={styles.sectionLabel}>
                  {t('nav.accounts')}
                </h2>
                <IconButton
                  label={t('nav.addAccount')}
                  shortcut={SHORTCUTS.newAccount.display}
                  icon={<Plus />}
                  size="small"
                  className={styles.add}
                  onPress={() => dialogs.open({ kind: 'newAccount' })}
                />
              </div>
              <ul {...accountRows.listProps} className={styles.list}>
                <li>
                  <SidebarItem
                    href="/accounts"
                    icon={<LayoutGrid />}
                    label={t('nav.overview')}
                    isCurrent={pathname === '/accounts'}
                  />
                </li>
                {accountRows.entries.map((entry) => (
                  <li key={entry.key} {...accountRows.rowProps(entry)}>
                    <SidebarAccountItem
                      view={entry.item}
                      isCurrent={pathname === `/accounts/${entry.item.instance.slot}`}
                    />
                  </li>
                ))}
                <DeliveryProgress />
              </ul>
            </section>
            <section className={styles.section} aria-labelledby={manageHeading}>
              <div className={styles.sectionHeader}>
                <h2 id={manageHeading} className={styles.sectionLabel}>
                  {t('nav.manage')}
                </h2>
              </div>
              <ul className={styles.list}>
                <li>
                  <SidebarItem
                    href="/proxies"
                    icon={<Route />}
                    label={t('nav.proxies')}
                    isCurrent={pathname === '/proxies'}
                    trailing={proxiesNeedAttention ? attention : undefined}
                  />
                </li>
                <li>
                  <SidebarItem
                    href="/folders"
                    icon={<Folder />}
                    label={t('nav.folders')}
                    isCurrent={pathname === '/folders'}
                    trailing={foldersNeedAttention ? attention : undefined}
                  />
                </li>
                <li>
                  <SidebarItem
                    href="/mcp"
                    icon={<Plug />}
                    label={t('nav.mcp')}
                    isCurrent={pathname === '/mcp'}
                  />
                </li>
                <li>
                  <SidebarItem
                    href="/ssh"
                    icon={<Server />}
                    label={t('nav.sshServers')}
                    isCurrent={pathname === '/ssh' || pathname.startsWith('/ssh/')}
                  />
                </li>
                <li>
                  <CrewItem isCurrent={pathname === '/team'} />
                </li>
                <StoreSidebarItem
                  isCurrent={pathname === '/store' || pathname.startsWith('/store/')}
                />
              </ul>
            </section>
            {pluginPages.length > 0 && (
              <section className={styles.section} aria-labelledby={pluginsHeading}>
                <div className={styles.sectionHeader}>
                  <h2 id={pluginsHeading} className={styles.sectionLabel}>
                    {t('pluginFrames.sidebarHeading')}
                  </h2>
                </div>
                <ul className={styles.list}>
                  <PluginSidebarItems pages={pluginPages} pathname={pathname} />
                </ul>
              </section>
            )}
          </nav>
          <div className={styles.footer}>
            <SidebarProfileItem isCurrent={pathname.startsWith('/settings')} />
          </div>
        </SidebarSelection>
      </div>
    </div>
  );
}
