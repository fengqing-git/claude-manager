import { useMemo, useState } from 'react';
import { type Key, SelectionIndicator, Tab, TabList, TabPanel, Tabs } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { PluginIcon } from '@/features/plugins/installed/PluginIcon';
import { Clipped } from '@/features/store/community/Clipped';
import type { InstalledPlugin } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import segmented from '@/ui/SegmentedControl.module.css';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { DevBadge } from '../DevBadge';
import { isDevPlugin, shownSlug } from '../devSlug';
import { AbilitiesView } from './AbilitiesView';
import styles from './DevToolsSheet.module.css';
import { EventsView } from './EventsView';
import { LogActions, LogView } from './LogView';
import { type LogFilter, matchingLines, NO_FILTER } from './logLines';
import { ResourcesView } from './ResourcesView';
import { UsagePanel } from './UsagePanel';
import { useDevLogs } from './useDevLogs';

export type DevToolsView = 'logs' | 'abilities' | 'resources' | 'events';

const VIEWS: readonly DevToolsView[] = ['logs', 'abilities', 'resources', 'events'];

export interface DevToolsSheetProps extends ModalProps {
  plugin: InstalledPlugin;
  /** The view it opens on; 記錄 when left out. */
  view?: DevToolsView;
}

function PluginLine({ plugin }: { plugin: InstalledPlugin }) {
  const { t } = useTranslation();
  return (
    <span className={styles.meta}>
      {isDevPlugin(plugin) && <DevBadge />}
      <span className={styles.slug}>{shownSlug(plugin)}</span>
      <span aria-hidden="true">·</span>
      <span>
        {t('developer.plugins.version', { version: plugin.version, build: plugin.build })}
      </span>
    </span>
  );
}

/**
 * A plugin as its developer sees it while it runs: its log as it is written, the methods it
 * calls, what it costs, and the events it is sent. Each view is read only while it is shown.
 */
export function DevToolsSheet({ plugin, view: asked = 'logs', ...props }: DevToolsSheetProps) {
  const { t } = useTranslation();
  const [view, setView] = useState(asked);
  // Every opening starts on the view asked for.
  const opening = props.isOpen ? asked : null;
  const [opened, setOpened] = useState(opening);
  if (opening !== opened) {
    setOpened(opening);
    if (opening) setView(opening);
  }
  const logs = useDevLogs(plugin.id, props.isOpen && view === 'logs');
  const [filter, setFilter] = useState<LogFilter>(NO_FILTER);
  const lines = logs.book?.lines;
  const matching = useMemo(() => matchingLines(lines ?? [], filter), [lines, filter]);

  return (
    <Sheet
      {...props}
      size="large"
      leading={<PluginIcon plugin={plugin} size={40} />}
      title={<Clipped>{plugin.name}</Clipped>}
      description={<PluginLine plugin={plugin} />}
      bodyClassName={styles.body}
      footer={(close) => (
        <>
          {view === 'logs' && <LogActions feed={logs} matching={matching} />}
          <Button variant="primary" onPress={close}>
            {t('common.done')}
          </Button>
        </>
      )}
    >
      <Tabs
        selectedKey={view}
        onSelectionChange={(key: Key) => setView(key as DevToolsView)}
        className={styles.tabs}
      >
        <div className={styles.bar}>
          <TabList aria-label={t('devTools.views.label')} className={segmented.group}>
            {VIEWS.map((id) => (
              <Tab key={id} id={id} className={classNames(segmented.segment, styles.view)}>
                <SelectionIndicator className={segmented.thumb} />
                {t(`devTools.views.${id}`)}
              </Tab>
            ))}
          </TabList>
        </div>
        <TabPanel id="logs" className={classNames(styles.panel, styles.logs)}>
          <LogView feed={logs} filter={filter} onFilterChange={setFilter} matching={matching} />
        </TabPanel>
        <TabPanel id="abilities" className={styles.panel}>
          <UsagePanel plugin={plugin.id}>{(usage) => <AbilitiesView usage={usage} />}</UsagePanel>
        </TabPanel>
        <TabPanel id="resources" className={styles.panel}>
          <UsagePanel plugin={plugin.id}>{(usage) => <ResourcesView usage={usage} />}</UsagePanel>
        </TabPanel>
        <TabPanel id="events" className={styles.panel}>
          <UsagePanel plugin={plugin.id}>{(usage) => <EventsView usage={usage} />}</UsagePanel>
        </TabPanel>
      </Tabs>
    </Sheet>
  );
}
