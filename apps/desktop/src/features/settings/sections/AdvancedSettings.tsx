import { startTransition, useId, useOptimistic } from 'react';
import { useTranslation } from 'react-i18next';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import styles from './settings.module.css';
import { useChatEngine } from './useChatEngine';

export { isEngineOn, preferenceFor } from './chatEngine';

/** Settings › Advanced: the conversation engine new chat tabs start on (`stage2.md`, 遷移與回退). */
export function AdvancedSettings() {
  const { t } = useTranslation();
  const descriptionId = useId();
  const engine = useChatEngine();
  // The switch moves at once; a refused change goes back once saving ends.
  const [isShownOn, showOn] = useOptimistic(engine.isOn);
  if (!engine.hasPreferences) return null;
  return (
    <div className={styles.stack}>
      <SettingsGroup>
        <SettingsRow
          label={t('settings.advanced.chatEngine')}
          descriptionId={descriptionId}
          description={t(
            engine.isPaused
              ? 'settings.advanced.chatEnginePaused'
              : 'settings.advanced.chatEngineLead',
          )}
        >
          <Switch
            aria-label={t('settings.advanced.chatEngine')}
            aria-describedby={descriptionId}
            isSelected={isShownOn}
            isDisabled={engine.isPaused || !engine.isKnown}
            onChange={(isOn) =>
              startTransition(async () => {
                showOn(isOn);
                await engine.turn(isOn);
              })
            }
          />
        </SettingsRow>
      </SettingsGroup>
    </div>
  );
}
