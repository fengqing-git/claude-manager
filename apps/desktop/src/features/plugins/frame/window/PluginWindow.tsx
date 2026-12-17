import { useTranslation } from 'react-i18next';
import { WindowSessionBar } from '@/features/grants/WindowSessionBar';
import { Banner } from '@/ui/Banner';
import { PluginFrameEnvironmentProvider } from '../environment';
import { PluginFrame } from '../PluginFrame';
import type { PluginWindowSource } from './feed';
import styles from './PluginWindow.module.css';
import { usePluginWindow } from './usePluginWindow';

/** A plugin's `window` page in a window of its own. */
export function PluginWindow({ source }: { source: PluginWindowSource }) {
  const { t } = useTranslation();
  const { plugin, placement, grant, isConnected, environment } = usePluginWindow(source);
  return (
    <div className={styles.window}>
      <WindowSessionBar
        grant={grant}
        isConnected={isConnected}
        onEnd={(id) => source.endGrant(id)}
        className={styles.session}
      />
      {!isConnected && (
        <Banner tone="warn" className={styles.banner}>
          <span className={styles.bannerTitle}>{t('pluginFrames.disconnected.title')}</span>
          <span>{t('pluginFrames.disconnected.body')}</span>
        </Banner>
      )}
      <main className={styles.content}>
        <PluginFrameEnvironmentProvider value={environment}>
          <PluginFrame plugin={plugin} placement={placement} where="window" />
        </PluginFrameEnvironmentProvider>
      </main>
    </div>
  );
}
