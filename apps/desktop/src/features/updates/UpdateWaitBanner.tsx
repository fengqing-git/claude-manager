import { Hourglass } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import styles from './UpdateWaitBanner.module.css';
import type { UpdateWait } from './updateWait';
import { cancelUpdateWait } from './updateWaitStore';
import { useWaitWords } from './waitWords';

export interface UpdateWaitBannerProps {
  wait: Exclude<UpdateWait, { kind: 'idle' }>;
  /** Closing it hides the update's banner for this version, as closing that one does. */
  onDismiss: () => void;
  className?: string;
}

const TONES = {
  waiting: 'info',
  installing: 'progress',
  stopped: 'info',
  failed: 'danger',
} as const;

/**
 * 「這一輪結束後更新到 0.2.0 · 還在等 2 段對話」 while turns end, then installing, or why it did not
 * install by itself: asked again after the limit or new work, or the install failed.
 */
export function UpdateWaitBanner({ wait, onDismiss, className }: UpdateWaitBannerProps) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const words = useWaitWords(wait);
  if (!words) return null;
  const openSheet = (
    <Button size="small" onPress={() => dialogs.open({ kind: 'update' })}>
      {t('appUpdate.open')}
    </Button>
  );
  const isOver = wait.kind === 'stopped' || wait.kind === 'failed';
  return (
    <Banner
      tone={TONES[wait.kind]}
      icon={wait.kind === 'waiting' ? <Hourglass /> : undefined}
      className={className}
      onDismiss={
        isOver
          ? () => {
              cancelUpdateWait();
              onDismiss();
            }
          : undefined
      }
      actions={
        wait.kind === 'waiting' ? (
          <>
            {openSheet}
            <Button size="small" onPress={cancelUpdateWait}>
              {t('appUpdate.cancelWait')}
            </Button>
          </>
        ) : isOver ? (
          openSheet
        ) : undefined
      }
    >
      <span className={styles.text}>{words.text}</span>
      {words.detail && <span className={styles.detail}>{words.detail}</span>}
    </Banner>
  );
}
