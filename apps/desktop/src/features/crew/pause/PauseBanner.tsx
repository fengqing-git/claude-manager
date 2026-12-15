import { Pause, Play } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { pluginName } from '../model/plugins';
import { useWhen } from '../useWhen';
import styles from './PauseBanner.module.css';
import { usePauseAll } from './usePauseAll';

/**
 * A thin amber line under the header while all work is paused: since when, which plugin paused it
 * if one did, that nothing is lost, and the way back. It opens and folds with what follows moving
 * along.
 */
export function PauseBanner() {
  const { t } = useTranslation();
  const when = useWhen();
  const pause = usePauseAll();
  const since = pause.state?.since;
  const plugin = pause.state?.plugin;
  const sinceWords = () => {
    if (!since) return t('crew.pause.pill.paused');
    const time = when.clock(since);
    return plugin
      ? t('crew.pause.banner.byPlugin', { name: pluginName(t, plugin), time })
      : t('crew.pause.banner.since', { time });
  };
  return (
    <Collapse isOpen={pause.isPaused} className={styles.frame}>
      <div className={styles.banner}>
        <p className={styles.words}>
          <Pause className={styles.icon} aria-hidden="true" />
          <span className={styles.since}>{sinceWords()}</span>
          <span className={styles.note}>{t('crew.pause.banner.note')}</span>
        </p>
        <Button
          size="small"
          icon={<Play className={styles.play} />}
          className={styles.resume}
          onPress={pause.resume}
        >
          {t('crew.pause.pill.resume')}
        </Button>
      </div>
    </Collapse>
  );
}
