import { X } from 'lucide-react';
import type { PointerEvent } from 'react';
import { useTranslation } from 'react-i18next';
import { WindowSessionBar } from '@/features/grants/WindowSessionBar';
import { PluginTile } from '@/features/plugins/installed/PluginTile';
import { IconButton } from '@/ui/IconButton';
import { PluginFrameEnvironmentProvider } from '../environment';
import { OtherText } from '../OtherText';
import { PluginFrame } from '../PluginFrame';
import styles from './FloatingWindow.module.css';
import type { FloatingControls, PluginWindowSource } from './feed';
import { usePluginWindow } from './usePluginWindow';

/**
 * A plugin's page in a small window above all others. The strip over it is the app's: which
 * plugin this is, a place to take the window by, and the one button that closes it. While
 * someone else operates this computer, the bar that says so stands over the strip.
 */
export function FloatingWindow({
  source,
  controls,
}: {
  source: PluginWindowSource;
  controls: FloatingControls;
}) {
  const { t } = useTranslation();
  const { plugin, placement, icon, grant, isConnected, environment } = usePluginWindow(source);
  const name = plugin?.name ?? '';

  const drag = (event: PointerEvent<HTMLElement>) => {
    const isOnButton = event.target instanceof Element && event.target.closest('button') !== null;
    if (event.button === 0 && !isOnButton) controls.drag();
  };

  return (
    <div className={styles.window}>
      <div className={styles.top} data-operated={grant ? '' : undefined} onPointerDown={drag}>
        <WindowSessionBar
          look="strip"
          grant={grant}
          isConnected={isConnected}
          onEnd={(id) => source.endGrant(id)}
          className={styles.session}
        />
        <header className={styles.strip}>
          {name && (
            <>
              <PluginTile name={name} picture={icon} size={18} />
              <OtherText className={styles.name}>{name}</OtherText>
            </>
          )}
          <IconButton
            size="small"
            label={t('common.close')}
            icon={<X />}
            tooltipPlacement="bottom"
            className={styles.close}
            onPress={controls.close}
          />
        </header>
      </div>
      <main className={styles.content}>
        <PluginFrameEnvironmentProvider value={environment}>
          <PluginFrame
            plugin={plugin}
            placement={placement}
            where="window"
            density="compact"
            onShown={controls.ready}
          />
        </PluginFrameEnvironmentProvider>
      </main>
    </div>
  );
}
