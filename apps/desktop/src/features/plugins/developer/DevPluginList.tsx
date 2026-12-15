import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useInstalledPlugins } from '@/features/plugins/installed/usePlugins';
import type { DevStatus } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { DevPluginRow } from './DevPluginRow';
import { RemoveDevDialog } from './RemoveDevDialog';
import { DevToolsSheet, type DevToolsView } from './tools/DevToolsSheet';

type Opened = { kind: 'tools'; id: string; view: DevToolsView } | { kind: 'remove'; id: string };

/** The plugins loaded from folders, in the order they were first loaded. */
export function DevPluginList({ status }: { status: DevStatus }) {
  const { t } = useTranslation();
  const { data: list } = useInstalledPlugins();
  const motion = useListMotion(status.plugins, (plugin) => plugin.id);
  const [opened, setOpened] = useState<Opened | null>(null);
  const installedOf = (id: string) => list?.plugins.find((plugin) => plugin.id === id);
  const openedDev = opened ? status.plugins.find((plugin) => plugin.id === opened.id) : undefined;
  const openedInstalled = opened ? installedOf(opened.id) : undefined;
  const close = (isOpen: boolean) => {
    if (!isOpen) setOpened(null);
  };

  return (
    <div {...motion.listProps}>
      <SettingsGroup title={t('developer.plugins.title')} asList>
        {motion.entries.map((entry) => (
          <DevPluginRow
            key={entry.key}
            dev={entry.item}
            installed={installedOf(entry.item.id)}
            isDevMode={status.enabled}
            motion={motion.rowProps(entry)}
            onTools={(view) => setOpened({ kind: 'tools', id: entry.item.id, view })}
            onRemove={() => setOpened({ kind: 'remove', id: entry.item.id })}
          />
        ))}
      </SettingsGroup>
      {opened?.kind === 'tools' && openedInstalled && (
        <DevToolsSheet isOpen plugin={openedInstalled} view={opened.view} onOpenChange={close} />
      )}
      {opened?.kind === 'remove' && openedDev && (
        <RemoveDevDialog isOpen plugin={openedDev} onOpenChange={close} />
      )}
    </div>
  );
}
