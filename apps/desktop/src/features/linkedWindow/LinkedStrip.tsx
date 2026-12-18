import { Unplug } from 'lucide-react';
import { type ReactNode, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { TrafficLights } from '@/app/TrafficLights';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { PluginTile } from '@/features/plugins/installed/PluginTile';
import type { LinkedWindowInfo } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import styles from './LinkedStrip.module.css';
import { Whose } from './Whose';

/**
 * The strip along the top of a linked window: whose computer it shows and which plugin opened
 * it, for as long as it is open. No page or dialog covers it, and its one button ends the window
 * itself. It is the window's title bar too, so on Windows `children` are the window's buttons.
 */
export function LinkedStrip({
  linked,
  children,
}: {
  linked: LinkedWindowInfo;
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const textId = useId();
  const [isAsking, setAsking] = useState(false);
  const [isEnding, setEnding] = useState(false);
  const label = linked.bannerLabel;
  const by = t('linkedWindow.by', { plugin: linked.plugin });

  const end = () => {
    setEnding(true);
    host.endLinkedWindow().catch((error: unknown) => {
      setEnding(false);
      setAsking(false);
      showError(error);
    });
  };

  return (
    <>
      <section
        className={styles.strip}
        aria-labelledby={textId}
        data-react-aria-top-layer="true"
        data-tauri-drag-region
      >
        <TrafficLights />
        <PluginTile
          name={linked.plugin}
          picture={linked.icon?.dataUrl}
          size={18}
          className={styles.icon}
        />
        <p
          id={textId}
          className={styles.text}
          title={`${t('linkedWindow.whose', { label })} · ${by}`}
          data-tauri-drag-region
        >
          <Whose label={label} /> <span className={styles.by}>{by}</span>
        </p>
        <Button size="small" className={styles.end} onPress={() => setAsking(true)}>
          {t('linkedWindow.end')}
        </Button>
        {children}
      </section>
      <AlertDialog
        isOpen={isAsking}
        onOpenChange={setAsking}
        isDismissable={!isEnding}
        icon={<Unplug />}
        tone="info"
        title={t('linkedWindow.confirm.title', { label })}
        actions={(close) => (
          <>
            <Button onPress={close} isDisabled={isEnding} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button variant="primary" isPending={isEnding} onPress={end}>
              {t('linkedWindow.end')}
            </Button>
          </>
        )}
      >
        <p>{t('linkedWindow.confirm.body')}</p>
      </AlertDialog>
    </>
  );
}
