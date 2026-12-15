import { AppWindow, ShieldBan, TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { PluginIcon } from '@/features/plugins/installed/PluginIcon';
import { useInstalledPlugins } from '@/features/plugins/installed/usePlugins';
import { SidebarItem } from '@/ui/SidebarItem';
import { OtherText } from './OtherText';
import styles from './PluginSidebarItems.module.css';
import { type PlacedPage, placedPages } from './usePlugins';
import { openPluginWindow, pluginPagePath } from './windows';

/**
 * The sidebar's plugin pages and windows, of the plugins turned on. One the store's blocklist
 * stopped stays listed with a mark: its page tells why.
 */
export function useSidebarPluginPages(): PlacedPage[] {
  const { data } = useInstalledPlugins();
  const plugins = data?.plugins.filter((plugin) => plugin.enabled);
  return [...placedPages(plugins, 'sidebar'), ...placedPages(plugins, 'window')].sort(
    (a, b) =>
      (plugins?.indexOf(a.plugin) ?? 0) - (plugins?.indexOf(b.plugin) ?? 0) ||
      a.plugin.placements.indexOf(a.placement) - b.plugin.placements.indexOf(b.placement),
  );
}

/** Paths compared as the router may give them, encoded or not. */
function samePath(a: string, b: string): boolean {
  const decoded = (path: string) => {
    try {
      return decodeURIComponent(path);
    } catch {
      return path;
    }
  };
  return a === b || decoded(a) === decoded(b);
}

function Item({ page, pathname }: { page: PlacedPage; pathname: string }) {
  const { t } = useTranslation();
  const { plugin, placement } = page;
  const isWindow = placement.place === 'window';
  const href = isWindow ? undefined : pluginPagePath(plugin, placement);
  const mark = plugin.blocked ? (
    <ShieldBan className={styles.blocked} role="img" aria-label={t('pluginFrames.blockedMark')} />
  ) : plugin.state === 'failed' ? (
    <TriangleAlert className={styles.failed} role="img" aria-label={t('pluginFrames.failedMark')} />
  ) : isWindow ? (
    <AppWindow className={styles.window} role="img" aria-label={t('pluginFrames.opensWindow')} />
  ) : undefined;
  return (
    <SidebarItem
      href={href}
      onPress={
        isWindow ? () => void openPluginWindow(plugin, placement).catch(() => {}) : undefined
      }
      icon={<PluginIcon plugin={plugin} size={18} />}
      label={<OtherText>{placement.title || plugin.name}</OtherText>}
      isCurrent={href !== undefined && samePath(pathname, href)}
      trailing={mark}
    />
  );
}

export function PluginSidebarItems({ pages, pathname }: { pages: PlacedPage[]; pathname: string }) {
  return pages.map((page) => (
    <li key={`${page.plugin.id}\n${page.placement.id}`}>
      <Item page={page} pathname={pathname} />
    </li>
  ));
}
