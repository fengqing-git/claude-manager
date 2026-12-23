import { Puzzle } from 'lucide-react';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { PluginIcon } from '@/features/plugins/installed/PluginIcon';
import { EmptyState } from '@/ui/EmptyState';
import { StoreClosedState } from '../StoreClosedState';
import { useIsStoreClosed } from '../useIsStoreClosed';
import { MainWindowPluginFrames } from './environment';
import { OtherText } from './OtherText';
import { PluginFrame } from './PluginFrame';
import styles from './PluginSettings.module.css';
import { type PlacedPage, useEnabledPages } from './usePlugins';

/** The settings pages of the plugins turned on; a blocked one explains itself in its place. */
export function useSettingsPluginPages(): PlacedPage[] {
  return useEnabledPages('settings');
}

function PluginSection({ page }: { page: PlacedPage }) {
  const titleId = useId();
  const { plugin, placement } = page;
  const title = placement.title || plugin.name;
  return (
    <section className={styles.section} aria-labelledby={titleId}>
      <header className={styles.header}>
        <PluginIcon plugin={plugin} size={20} />
        <h3 id={titleId} className={styles.title}>
          <OtherText>{title}</OtherText>
        </h3>
        {title !== plugin.name && <OtherText className={styles.owner}>{plugin.name}</OtherText>}
      </header>
      <PluginFrame plugin={plugin} placement={placement} density="compact" />
    </section>
  );
}

/**
 * Settings › Plugins: each plugin's own settings page, as tall as it asks. Without one, whether
 * that is because the store isn't open to the member.
 */
export function PluginSettings() {
  const { t } = useTranslation();
  const pages = useSettingsPluginPages();
  const isStoreClosed = useIsStoreClosed();
  if (pages.length === 0) {
    if (isStoreClosed) return <StoreClosedState place="plugins" />;
    return (
      <EmptyState
        icon={<Puzzle />}
        title={t('pluginFrames.settingsEmpty.title')}
        description={t('pluginFrames.settingsEmpty.body')}
        headingLevel={3}
      />
    );
  }
  return (
    <MainWindowPluginFrames>
      <div className={styles.sections}>
        {pages.map((page) => (
          <PluginSection key={`${page.plugin.id}\n${page.placement.id}`} page={page} />
        ))}
      </div>
    </MainWindowPluginFrames>
  );
}
