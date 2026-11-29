import { SquareTerminal, X } from 'lucide-react';
import type { CSSProperties, MouseEvent } from 'react';
import { Tab } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { Spinner } from '@/ui/Spinner';
import styles from './SshTabItem.module.css';
import { closeSshTab } from './sshTabActions';
import type { SshTerminalTab } from './sshTerminalStore';

/** A capsule tab named after its server; the active one is underlined in the accent color. */
export function SshTabItem({
  tab,
  title,
  address,
  onContextMenu,
}: {
  tab: SshTerminalTab;
  title: string;
  /** `user@host:port`, for the tooltip. */
  address: string | null;
  onContextMenu: (event: MouseEvent<HTMLElement>, tab: SshTerminalTab) => void;
}) {
  const { t } = useTranslation();
  const busy = tab.phase === 'connecting' || tab.phase === 'starting';
  const status =
    tab.phase === 'exited'
      ? t('tabs.exited')
      : tab.phase === 'failed'
        ? t('tabs.failed')
        : busy
          ? t('tabs.starting')
          : null;
  return (
    <Tab
      id={tab.id}
      className={styles.tab}
      data-phase={tab.phase}
      aria-label={[title, status].filter(Boolean).join(t('common.listSeparator'))}
      style={{ '--hue': 'var(--color-accent)' } as CSSProperties}
      onAuxClick={(event) => {
        if (event.button === 1) closeSshTab(tab.id);
      }}
      onContextMenu={(event) => {
        event.preventDefault();
        onContextMenu(event, tab);
      }}
    >
      <span className={styles.icon} aria-hidden="true">
        {busy ? <Spinner size="small" /> : <SquareTerminal />}
      </span>
      <span className={styles.title} title={address ?? undefined}>
        {title}
      </span>
      {tab.phase === 'failed' && <span className={styles.problem} aria-hidden="true" />}
      <span
        className={styles.close}
        aria-hidden="true"
        onPointerDown={(event) => event.stopPropagation()}
        onClick={(event) => {
          event.stopPropagation();
          closeSshTab(tab.id);
        }}
      >
        <X />
      </span>
    </Tab>
  );
}
