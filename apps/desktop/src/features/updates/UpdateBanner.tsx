import { useSyncExternalStore } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import { UpdateWaitBanner } from './UpdateWaitBanner';
import { useUpdateWait } from './updateWaitStore';
import { useAppUpdate } from './useAppUpdate';

// Closing the banner hides it for that version while the app runs; a newer version brings it back.
let closedVersion: string | null = null;
const listeners = new Set<() => void>();

function close(version: string): void {
  closedVersion = version;
  for (const listener of listeners) listener();
}

function useClosedVersion(): string | null {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => closedVersion,
  );
}

/** Lets tests start over, as a new launch of the app would. */
export function resetUpdateBanner(): void {
  closedVersion = null;
}

/** 「新版本 0.2.0 可用」: a calm line on every page, with the way to the update sheet. */
export function UpdateBanner({ className }: { className?: string }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const update = useAppUpdate();
  const closed = useClosedVersion();
  const wait = useUpdateWait();
  const { latest, step, status } = update;
  if (!latest || status?.required || step === 'none') return null;
  // A wait the person chose shows even after the plain banner was closed.
  if (wait.kind !== 'idle' && wait.version === latest.version) {
    return (
      <UpdateWaitBanner wait={wait} className={className} onDismiss={() => close(latest.version)} />
    );
  }
  if (closed === latest.version) return null;
  const { version } = latest;
  const text =
    step === 'downloading'
      ? t('appUpdate.bannerDownloading', { version })
      : step === 'ready'
        ? t('appUpdate.bannerReady', { version })
        : t('appUpdate.banner', { version });
  return (
    <Banner
      tone="info"
      className={className}
      onDismiss={() => close(version)}
      actions={
        <Button size="small" onPress={() => dialogs.open({ kind: 'update' })}>
          {t('appUpdate.open')}
        </Button>
      }
    >
      {text}
    </Banner>
  );
}
