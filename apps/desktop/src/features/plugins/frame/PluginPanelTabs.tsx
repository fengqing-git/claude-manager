import { type ReactNode, useState } from 'react';
import { type Key, SelectionIndicator, Tab, TabList, TabPanel, Tabs } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { PluginIcon } from '@/features/plugins/installed/PluginIcon';
import { MainWindowPluginFrames } from './environment';
import { OtherText } from './OtherText';
import { PluginFrame } from './PluginFrame';
import styles from './PluginPanelTabs.module.css';
import { type PlacedPage, useEnabledPages } from './usePlugins';

const CREW = 'crew';

const keyOf = ({ plugin, placement }: PlacedPage) => `${plugin.id}\n${placement.id}`;

function PluginTab({ page }: { page: PlacedPage }) {
  return (
    <>
      <SelectionIndicator className={styles.thumb} />
      <PluginIcon plugin={page.plugin} size={14} />
      <OtherText className={styles.label}>{page.placement.title || page.plugin.name}</OtherText>
    </>
  );
}

/**
 * The crew panel, with a tab for each plugin page placed there. Without any, the panel is as it
 * was: no tabs at all. The crew's own tab stays mounted, so switching back finds it as it was.
 */
export function PluginPanelTabs({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const pages = useEnabledPages('crewPanel');
  const [selected, setSelected] = useState<Key>(CREW);
  if (pages.length === 0) return children;
  const current = pages.some((page) => keyOf(page) === selected) ? selected : CREW;
  return (
    <Tabs selectedKey={current} onSelectionChange={setSelected} className={styles.tabs}>
      <TabList aria-label={t('pluginFrames.panelTabs')} className={styles.tabList}>
        <Tab id={CREW} className={styles.tab}>
          <SelectionIndicator className={styles.thumb} />
          <span className={styles.label}>{t('pluginFrames.crewTab')}</span>
        </Tab>
        {pages.map((page) => (
          <Tab key={keyOf(page)} id={keyOf(page)} className={styles.tab}>
            <PluginTab page={page} />
          </Tab>
        ))}
      </TabList>
      <TabPanel id={CREW} shouldForceMount className={styles.panel}>
        {children}
      </TabPanel>
      {pages.map((page) => (
        <TabPanel key={keyOf(page)} id={keyOf(page)} className={styles.panel}>
          <MainWindowPluginFrames>
            <PluginFrame plugin={page.plugin} placement={page.placement} />
          </MainWindowPluginFrames>
        </TabPanel>
      ))}
    </Tabs>
  );
}
