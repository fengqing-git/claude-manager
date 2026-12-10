import { MonitorSmartphone, Ruler, ScanFace, ShieldAlert, SquareTerminal } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { PairedPhone } from '@/ipc/types';
import { SwitchGrantDialog } from './SwitchGrantDialog';
import styles from './TerminalDialog.module.css';
import type { useRemoteActions } from './useRemoteActions';

export interface TerminalDialogProps {
  phone: PairedPhone;
  actions: ReturnType<typeof useRemoteActions>;
  isOpen: boolean;
  onOpenChange: (isOpen: boolean) => void;
}

function Point({ icon, tone, children }: { icon: ReactNode; tone?: 'warn'; children: string }) {
  return (
    <li className={styles.point} data-tone={tone}>
      <span className={styles.glyph} aria-hidden="true">
        {icon}
      </span>
      <span className={styles.text}>{children}</span>
    </li>
  );
}

/**
 * 「要讓「…」使用終端機嗎？」: four things to know first. The phone sees and works this very
 * terminal; it can run anything, bypassing permissions included; the phone checks its owner
 * every time it opens it; and this computer's terminal keeps its size.
 */
export function TerminalDialog({ phone, actions, isOpen, onOpenChange }: TerminalDialogProps) {
  const { t } = useTranslation();
  return (
    <SwitchGrantDialog
      isOpen={isOpen}
      onOpenChange={onOpenChange}
      icon={<SquareTerminal />}
      title={t('settings.phone.terminal.title', { name: phone.name })}
      confirmLabel={t('settings.phone.terminal.confirm')}
      grantedTitle={t('settings.phone.terminal.granted', { name: phone.name })}
      purpose="terminal"
      grant={() => actions.grantTerminal(phone)}
    >
      <ul className={styles.points}>
        <Point icon={<MonitorSmartphone />}>{t('settings.phone.terminal.sameTerminal')}</Point>
        <Point icon={<ShieldAlert />} tone="warn">
          {t('settings.phone.terminal.anyCommand')}
        </Point>
        <Point icon={<ScanFace />}>{t('settings.phone.terminal.everyTime')}</Point>
        <Point icon={<Ruler />}>{t('settings.phone.terminal.sameSize')}</Point>
      </ul>
    </SwitchGrantDialog>
  );
}
