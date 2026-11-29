import { useNavigate } from '@tanstack/react-router';
import { ChevronLeft, Plus, SquareTerminal } from 'lucide-react';
import { useState } from 'react';
import { type Key, MenuTrigger, TabList, TabPanel, Tabs } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useShallow } from 'zustand/react/shallow';
import { SHORTCUTS, tabShortcut, useShortcuts } from '@/app/shortcuts';
import { FindBar } from '@/features/terminal/FindBar';
import { clearTerminal } from '@/features/terminal/terminalRegistry';
import { FONT_SIZE } from '@/features/terminal/theme';
import { useUpdatePreferences } from '@/ipc/mutations';
import { usePreferences, useSshServers } from '@/ipc/queries';
import { useResolvedTheme } from '@/lib/useResolvedTheme';
import { Button } from '@/ui/Button';
import { ContextMenu } from '@/ui/ContextMenu';
import { EmptyState } from '@/ui/EmptyState';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import { PageHeader } from '@/ui/PageHeader';
import { sshAddress } from '../sshServer';
import { SshTabContent } from './SshTabContent';
import { SshTabItem } from './SshTabItem';
import areaStyles from './SshTerminalCard.module.css';
import styles from './SshTerminalPage.module.css';
import { closeOtherSshTabs, closeSshTab, openSshTerminal } from './sshTabActions';
import { type SshTerminalTab, tabTitle, useSshTerminalStore } from './sshTerminalStore';

/** Tab, find, clear and font keys, as on an account's workspace. */
function useSshTerminalShortcuts(
  order: readonly string[],
  active: string | null,
  find: () => void,
) {
  const { data: preferences } = usePreferences();
  const updatePreferences = useUpdatePreferences();
  const { activateTab, cycleTab } = useSshTerminalStore.getState();
  const fontSize = preferences?.terminal.fontSize ?? FONT_SIZE.default;
  const setFontSize = (size: number) => {
    const next = Math.min(FONT_SIZE.max, Math.max(FONT_SIZE.min, size));
    if (next !== fontSize) updatePreferences.mutate({ terminal: { fontSize: next } });
  };
  useShortcuts([
    { shortcut: SHORTCUTS.closeTab, run: () => active && closeSshTab(active) },
    ...order.slice(0, 9).map((id, index) => ({
      shortcut: tabShortcut(index + 1),
      run: () => activateTab(id),
    })),
    { shortcut: SHORTCUTS.previousTab, run: () => cycleTab(-1) },
    { shortcut: SHORTCUTS.nextTab, run: () => cycleTab(1) },
    { shortcut: SHORTCUTS.find, run: () => active && find() },
    { shortcut: SHORTCUTS.findNext, run: () => active && find() },
    { shortcut: SHORTCUTS.clear, run: () => active && clearTerminal(active) },
    { shortcut: SHORTCUTS.fontBigger, run: () => setFontSize(fontSize + 1) },
    { shortcut: SHORTCUTS.fontSmaller, run: () => setFontSize(fontSize - 1) },
    { shortcut: SHORTCUTS.fontReset, run: () => setFontSize(FONT_SIZE.default) },
  ]);
}

/**
 * Shells on SSH servers, in tabs on the same opaque card as an account's terminals. Leaving
 * the page keeps every shell connected; closing a tab ends it.
 */
export function SshTerminalPage() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { data: servers } = useSshServers();
  const order = useSshTerminalStore((state) => state.order);
  const tabs = useSshTerminalStore(
    useShallow((state) => state.order.flatMap((id) => state.tabs[id] ?? [])),
  );
  const active = useSshTerminalStore((state) => state.active);
  const activateTab = useSshTerminalStore((state) => state.activateTab);
  const { data: preferences } = usePreferences();
  const appTheme = useResolvedTheme();
  const [menu, setMenu] = useState<{ tab: SshTerminalTab; x: number; y: number } | null>(null);
  const [findOpen, setFindOpen] = useState(false);
  useSshTerminalShortcuts(order, active, () => setFindOpen(true));

  const terminalTheme = preferences?.terminal.theme ?? 'system';
  // The card takes the terminal's scheme, so its tabs stay legible on a dark terminal.
  const scheme = terminalTheme === 'light' || terminalTheme === 'dark' ? terminalTheme : appTheme;
  const list = servers ?? [];
  const nameOf = (tab: SshTerminalTab) =>
    list.find((server) => server.id === tab.server)?.name ?? tab.name;
  const back = () => void navigate({ to: '/ssh' });
  const selected = active ?? tabs[0]?.id ?? null;

  const newTab = (
    <MenuTrigger>
      <IconButton
        label={t('sshServers.terminals.newTab')}
        icon={<Plus />}
        size="small"
        isDisabled={list.length === 0}
      />
      <Menu placement="bottom start" aria-label={t('sshServers.terminals.newTab')}>
        {list.map((server) => (
          <MenuItem
            key={server.id}
            id={server.id}
            icon={<SquareTerminal />}
            detail={sshAddress(server)}
            textValue={server.name}
            onAction={() => openSshTerminal(server)}
          >
            {server.name}
          </MenuItem>
        ))}
      </Menu>
    </MenuTrigger>
  );

  return (
    <div className={styles.page}>
      <div className={styles.header}>
        <PageHeader
          title={t('sshServers.terminals.title')}
          meta={
            tabs.length > 0 ? t('sshServers.terminals.count', { count: tabs.length }) : undefined
          }
          actions={
            <Button variant="plain" icon={<ChevronLeft />} onPress={back}>
              {t('sshServers.terminals.back')}
            </Button>
          }
        />
      </div>
      <div className={styles.body}>
        <section
          className={areaStyles.card}
          style={{ colorScheme: scheme }}
          aria-label={t('sshServers.terminals.title')}
        >
          {tabs.length > 0 && selected && (
            <Tabs
              className={areaStyles.tabs}
              selectedKey={selected}
              onSelectionChange={(key: Key) => activateTab(String(key))}
            >
              <TabList aria-label={t('sshServers.terminals.tabs')} className={areaStyles.tabList}>
                {tabs.map((tab) => {
                  const server = list.find((entry) => entry.id === tab.server);
                  return (
                    <SshTabItem
                      key={tab.id}
                      tab={tab}
                      title={tabTitle(tab, tabs, nameOf(tab))}
                      address={server ? sshAddress(server) : null}
                      onContextMenu={(event, target) =>
                        setMenu({ tab: target, x: event.clientX, y: event.clientY })
                      }
                    />
                  );
                })}
              </TabList>
              {tabs.map((tab) => (
                <TabPanel key={tab.id} id={tab.id} className={areaStyles.panel}>
                  <SshTabContent tab={tab} />
                </TabPanel>
              ))}
            </Tabs>
          )}
          <div className={areaStyles.add}>{newTab}</div>
          {tabs.length === 0 && (
            <div className={areaStyles.empty}>
              <EmptyState
                icon={<SquareTerminal />}
                title={t('sshServers.terminals.emptyTitle')}
                description={t('sshServers.terminals.emptyDescription')}
                actions={
                  <Button variant="primary" onPress={back}>
                    {t('sshServers.terminals.backToList')}
                  </Button>
                }
              />
            </div>
          )}
          {findOpen && selected && (
            <FindBar key={selected} tabId={selected} onClose={() => setFindOpen(false)} />
          )}
          <ContextMenu
            state={{ position: menu, close: () => setMenu(null) }}
            aria-label={t('sshServers.terminals.tabs')}
          >
            <MenuItem id="close" onAction={() => menu && closeSshTab(menu.tab.id)}>
              {t('tabs.close')}
            </MenuItem>
            <MenuItem
              id="closeOthers"
              isDisabled={tabs.length < 2}
              onAction={() => menu && closeOtherSshTabs(menu.tab.id)}
            >
              {t('tabs.closeOthers')}
            </MenuItem>
          </ContextMenu>
        </section>
      </div>
    </div>
  );
}
