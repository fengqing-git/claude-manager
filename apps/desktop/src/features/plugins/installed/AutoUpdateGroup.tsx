import { RefreshCw } from 'lucide-react';
import { useId } from 'react';
import { Trans, useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useFormat, useNow } from '@/lib/useFormat';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import styles from './InstalledPlugins.module.css';
import { useSetAutoUpdate } from './usePlugins';

/** When the store last answered about every plugin, kept current as time passes. */
function LastChecked({ at }: { at: string }) {
  const format = useFormat();
  const now = useNow(60_000);
  return (
    <span className={styles.autoChecked}>
      <Trans
        i18nKey="plugins.autoUpdate.checked"
        values={{ time: format.relative(at, now) }}
        components={{ time: <time dateTime={at} title={format.dateTime(at)} /> }}
      />
    </span>
  );
}

/**
 * The one switch for every plugin: new versions install while the plugin is idle. Says when
 * the store was last asked, once it ever answered.
 */
export function AutoUpdateGroup({ isOn, checkedAt }: { isOn: boolean; checkedAt?: string }) {
  const { t } = useTranslation();
  const showError = useErrorToast();
  const setAutoUpdate = useSetAutoUpdate((error) => showError(error));
  const labelId = useId();
  const descriptionId = useId();
  return (
    <SettingsGroup>
      <SettingsRow
        className={styles.autoRow}
        label={
          <span className={styles.autoLabel}>
            <span className={styles.glyph} aria-hidden="true">
              <RefreshCw />
            </span>
            <span className={styles.autoText}>
              <span id={labelId}>{t('plugins.autoUpdate.label')}</span>
              <span id={descriptionId} className={styles.autoDescription}>
                {t('plugins.autoUpdate.description')}
              </span>
              {checkedAt && <LastChecked at={checkedAt} />}
            </span>
          </span>
        }
      >
        <Switch
          aria-labelledby={labelId}
          aria-describedby={descriptionId}
          isSelected={isOn}
          onChange={(enabled) => setAutoUpdate.mutate(enabled)}
        />
      </SettingsRow>
    </SettingsGroup>
  );
}
