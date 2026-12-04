import {
  ArrowRightLeft,
  Cable,
  CircleUserRound,
  Cpu,
  Folder,
  Globe,
  type LucideIcon,
  MessagesSquare,
  PanelsTopLeft,
  Sparkles,
  SquareTerminal,
  Trash,
} from 'lucide-react';
import { useCallback, useRef, useState } from 'react';
import { type Key, SelectionIndicator, Tab, TabList, TabPanel, Tabs } from 'react-aria-components';
import { flushSync } from 'react-dom';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useInstanceById } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import styles from './AccountSettingsSheet.module.css';
import { AccountSettingsNavigation } from './accountSettingsNavigation';
import { ACCOUNT_SETTINGS_SECTIONS, type AccountSettingsSection } from './accountSettingsSections';
import { useGuestBrowser } from './browser/guestBrowser';
import { ConnectionSection } from './settings/ConnectionSection';
import { ConversationsSection } from './settings/ConversationsSection';
import { FoldersSection } from './settings/FoldersSection';
import { GeneralSection } from './settings/GeneralSection';
import { HardwareSection } from './settings/HardwareSection';
import { LinuxSection } from './settings/LinuxSection';
import { BrowserLocalServicesSection } from './settings/localServices/BrowserLocalServicesSection';
import { PersonalizationSection } from './settings/personalization/PersonalizationSection';
import { PortsSection } from './settings/ports/PortsSection';
import { TransferSection } from './settings/TransferSection';

export interface AccountSettingsSheetProps extends ModalProps {
  instanceId: InstanceId;
  initialSection?: AccountSettingsSection;
}

const SECTIONS = {
  general: GeneralSection,
  personalization: PersonalizationSection,
  connection: ConnectionSection,
  localServices: BrowserLocalServicesSection,
  linux: LinuxSection,
  hardware: HardwareSection,
  ports: PortsSection,
  conversations: ConversationsSection,
  folders: FoldersSection,
  transfer: TransferSection,
} as const;

const ICONS: Record<AccountSettingsSection, LucideIcon> = {
  general: CircleUserRound,
  personalization: Sparkles,
  connection: Globe,
  localServices: PanelsTopLeft,
  linux: SquareTerminal,
  hardware: Cpu,
  ports: Cable,
  conversations: MessagesSquare,
  folders: Folder,
  transfer: ArrowRightLeft,
};

/** Everything about one account, applied as it changes; restarts are offered, never forced. */
export function AccountSettingsSheet({
  instanceId,
  initialSection = 'general',
  ...props
}: AccountSettingsSheetProps) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const client = useDaemon();
  const showError = useErrorToast();
  const view = useInstanceById(instanceId);
  const isGuest = useGuestBrowser();
  const [section, setSection] = useState<AccountSettingsSection>(initialSection);
  const nav = useRef<HTMLDivElement>(null);
  // The section that asked unmounts, so focus moves to the tab now selected.
  const showSection = useCallback((next: AccountSettingsSection) => {
    flushSync(() => setSection(next));
    nav.current?.querySelector<HTMLElement>('[role="tab"][aria-selected="true"]')?.focus();
  }, []);
  if (!view) return null;
  const { name } = view.instance;
  // 本機網站 is the account browser's; Chrome inside Linux needs none.
  const sections = ACCOUNT_SETTINGS_SECTIONS.filter((id) => id !== 'localServices' || !isGuest);
  const selected = sections.includes(section) ? section : 'general';
  const { pendingRestart, state } = view.status;
  const restart = () =>
    void client
      .call('instance.restart', { instance: instanceId, wait: false })
      .catch((error: unknown) => showError(error, { instanceId }));

  return (
    <Sheet
      {...props}
      size="large"
      title={t('accountSettings.title', { name })}
      leading={<AccountAvatar instance={view.instance} size="medium" />}
      bodyClassName={styles.body}
      footer={(close) => (
        <Button variant="primary" onPress={close}>
          {t('common.done')}
        </Button>
      )}
    >
      <AccountSettingsNavigation.Provider value={showSection}>
        <Tabs
          orientation="vertical"
          selectedKey={selected}
          onSelectionChange={(key: Key) => setSection(key as AccountSettingsSection)}
          className={styles.tabs}
        >
          <div className={styles.sidebar}>
            <TabList
              ref={nav}
              aria-label={t('accountSettings.sectionsLabel')}
              className={styles.nav}
            >
              {sections.map((id) => {
                const Icon = ICONS[id];
                return (
                  <Tab key={id} id={id} className={styles.navItem}>
                    <SelectionIndicator className={styles.navThumb} isSelected={id === selected} />
                    <Icon aria-hidden="true" className={styles.navIcon} />
                    <span className={styles.navLabel}>{t(`accountSettings.sections.${id}`)}</span>
                  </Tab>
                );
              })}
            </TabList>
            <Button
              variant="plain"
              tone="danger"
              icon={<Trash />}
              className={styles.delete}
              onPress={() => dialogs.open({ kind: 'deleteAccount', instanceId })}
            >
              {t('accountSettings.delete')}
            </Button>
          </div>
          {sections.map((id) => {
            const Section = SECTIONS[id];
            return (
              <TabPanel key={id} id={id} className={styles.panel}>
                {pendingRestart && state.kind === 'running' && (
                  <div className={styles.restart} role="status">
                    <span>{t('accountSettings.restartToApply')}</span>
                    <Button size="small" onPress={restart}>
                      {t('common.restartNow')}
                    </Button>
                  </div>
                )}
                <Section key={view.instance.id} view={view} />
              </TabPanel>
            );
          })}
        </Tabs>
      </AccountSettingsNavigation.Provider>
    </Sheet>
  );
}
