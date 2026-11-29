import { SquareTerminal } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { DesktopAppIcon } from '@/features/accounts/desktop/desktopIcon';
import { desktopStatusText } from '@/features/accounts/desktop/desktopText';
import { useAccountDesktop } from '@/features/accounts/desktop/useAccountDesktop';
import { useBothSides } from '@/features/accounts/startChoice/useBothSides';
import type { InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { StatusDot } from '@/ui/StatusDot';
import styles from './DesktopInUseState.module.css';

/**
 * The empty workspace of an account used from 桌面版: where it is, the way back to its
 * windows, and the way over to 終端機版, which asks before both run.
 */
export function DesktopInUseState({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const format = useFormat();
  const desktop = useAccountDesktop(view.instance.id);
  const sides = useBothSides(view);
  const progress = desktopStatusText(desktop.status, t, format.bytes);
  const isUp = desktop.status?.phase === 'running';
  const label = progress?.label ?? t('startChoice.inUse.running', { name: view.instance.name });

  return (
    <EmptyState
      icon={<DesktopAppIcon />}
      title={t('startChoice.inUse.title')}
      description={
        <span className={styles.line}>
          <StatusDot tone={isUp ? 'ok' : 'warn'} size="small" className={styles.dot} />
          {/* Only the phase is announced; the download's bytes change too often to read out. */}
          <span role="status">{label}</span>
          {progress?.amount && (
            <>
              <span aria-hidden="true">·</span>
              <span>{progress.amount}</span>
            </>
          )}
        </span>
      }
      actions={
        <>
          <Button
            variant="primary"
            icon={<DesktopAppIcon />}
            isPending={desktop.busy}
            onPress={desktop.open}
          >
            {t('startChoice.inUse.back')}
          </Button>
          <Button icon={<SquareTerminal />} onPress={sides.switchToTerminal}>
            {t('startChoice.inUse.switch')}
          </Button>
        </>
      }
    />
  );
}
