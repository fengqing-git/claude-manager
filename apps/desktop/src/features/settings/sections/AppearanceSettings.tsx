import { useTranslation } from 'react-i18next';
import { setUiPreferences, useUiPreferences } from '@/app/uiPreferences';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { FONT_SIZE, type TerminalThemeId, terminalTheme } from '@/features/terminal/theme';
import { useTerminalConfig } from '@/features/terminal/useTerminalConfig';
import type { Appearance } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { useResolvedTheme } from '@/lib/useResolvedTheme';
import { useVoiceOver } from '@/lib/useVoiceOver';
import { NumberField } from '@/ui/NumberField';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import styles from './settings.module.css';
import { TerminalPreview } from './TerminalPreview';
import { usePreferenceChoices } from './usePreferenceChoices';
import { WallpaperGroup } from './WallpaperGroup';

export function AppearanceSettings() {
  const { t } = useTranslation();
  const appTheme = useResolvedTheme();
  const { reduceTransparency } = useUiPreferences();
  const { preferences, change } = usePreferenceChoices();
  // A linked window looks the way this computer's app does.
  const isLinked = useLinkedWindow() !== null;
  const isVoiceOverRunning = useVoiceOver();
  const terminal = useTerminalConfig();
  if (!preferences) return null;
  const { fontSize, theme, screenReader } = preferences.terminal;
  const iconAvatar = t(
    isWindows()
      ? 'settings.appearance.windows.desktopIconAvatar'
      : 'settings.appearance.desktopIconAvatar',
  );

  return (
    <div className={styles.stack}>
      <SettingsGroup>
        {!isLinked && (
          <SettingsRow label={t('settings.appearance.theme')}>
            <SegmentedControl<Appearance>
              aria-label={t('settings.appearance.theme')}
              value={preferences.appearance}
              onChange={(appearance) => change({ appearance })}
              segments={[
                { id: 'system', label: t('settings.appearance.themeSystem') },
                { id: 'light', label: t('settings.appearance.themeLight') },
                { id: 'dark', label: t('settings.appearance.themeDark') },
              ]}
            />
          </SettingsRow>
        )}
        <SettingsRow label={t('settings.appearance.reduceTransparency')}>
          <Switch
            aria-label={t('settings.appearance.reduceTransparency')}
            isSelected={reduceTransparency}
            onChange={(value) => setUiPreferences({ reduceTransparency: value })}
          />
        </SettingsRow>
        <SettingsRow
          label={iconAvatar}
          description={t('settings.appearance.desktopIconAvatarDescription')}
        >
          <Switch
            aria-label={iconAvatar}
            isSelected={preferences.desktopIconAvatar}
            onChange={(desktopIconAvatar) => change({ desktopIconAvatar })}
          />
        </SettingsRow>
      </SettingsGroup>
      <WallpaperGroup />
      <SettingsGroup title={t('settings.appearance.terminal')}>
        <SettingsRow className={styles.previewRow}>
          <TerminalPreview
            theme={terminalTheme(theme, appTheme)}
            fontSize={fontSize}
            label={t('settings.appearance.preview')}
            background={terminal.background}
            backdrop={terminal.overWallpaper ? terminal.theme.background : undefined}
          />
        </SettingsRow>
        <SettingsRow label={t('settings.appearance.fontSize')}>
          <NumberField
            aria-label={t('settings.appearance.fontSize')}
            value={fontSize}
            minValue={FONT_SIZE.min}
            maxValue={FONT_SIZE.max}
            onChange={(size) => {
              if (Number.isFinite(size)) change({ terminal: { fontSize: size } });
            }}
            className={styles.narrowNumber}
          />
        </SettingsRow>
        <SettingsRow label={t('settings.appearance.terminalTheme')}>
          <Select<TerminalThemeId>
            aria-label={t('settings.appearance.terminalTheme')}
            value={(['system', 'light', 'dark'] as const).find((id) => id === theme) ?? 'system'}
            onChange={(next) => change({ terminal: { theme: next } })}
            width="auto"
          >
            <SelectItem id="system">{t('settings.appearance.terminalThemeSystem')}</SelectItem>
            <SelectItem id="light">{t('settings.appearance.terminalThemeLight')}</SelectItem>
            <SelectItem id="dark">{t('settings.appearance.terminalThemeDark')}</SelectItem>
          </Select>
        </SettingsRow>
        <SettingsRow
          label={t('settings.appearance.screenReader')}
          description={
            isVoiceOverRunning && !screenReader
              ? t('settings.appearance.screenReaderVoiceOver')
              : t('settings.appearance.screenReaderDescription')
          }
        >
          <Switch
            aria-label={t('settings.appearance.screenReader')}
            isSelected={screenReader}
            onChange={(value) => change({ terminal: { screenReader: value } })}
          />
        </SettingsRow>
      </SettingsGroup>
    </div>
  );
}
