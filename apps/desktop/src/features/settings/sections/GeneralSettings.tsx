import { useEffect, useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useLinkedWindow } from '@/features/linkedWindow/linkedWindow';
import { languageTag } from '@/i18n';
import { useHost } from '@/ipc/DaemonProvider';
import type { Language, LanguagePreference, QuitBehavior } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';
import { StorageGroup } from './StorageGroup';
import styles from './settings.module.css';
import { usePreferenceChoices } from './usePreferenceChoices';

const IDLE_CHOICES = [0, 5, 15, 30, 60, 120];

const LANGUAGE_CHOICES = [
  ['zh-TW', 'settings.general.languageZhTW'],
  ['zh-CN', 'settings.general.languageZhCN'],
  ['ja', 'settings.general.languageJa'],
  ['en', 'settings.general.languageEn'],
] as const satisfies readonly (readonly [Language, string])[];

export function GeneralSettings() {
  const { t } = useTranslation();
  const host = useHost();
  const { preferences, change } = usePreferenceChoices();
  // A linked window speaks this computer's language, and only this computer opens its app.
  const isLinked = useLinkedWindow() !== null;
  const [launchAtLogin, setLaunchAtLogin] = useState<boolean | null>(null);
  const dockDescriptionId = useId();

  useEffect(() => {
    if (!isLinked) void host.getLaunchAtLogin().then(setLaunchAtLogin);
  }, [host, isLinked]);

  if (!preferences) return null;
  const windows = isWindows();
  const trayLabel = t(windows ? 'settings.general.windows.menuBar' : 'settings.general.menuBar');
  const dockLabel = t('settings.general.hideDockIcon');
  const copyLabel = t(
    windows ? 'settings.general.windows.copyFromLinux' : 'settings.general.copyFromLinux',
  );
  const idleChoices = IDLE_CHOICES.includes(preferences.idleStopMinutes)
    ? IDLE_CHOICES
    : [...IDLE_CHOICES, preferences.idleStopMinutes].sort((a, b) => a - b);

  return (
    <div className={styles.stack}>
      <SettingsGroup>
        {!isLinked && (
          <>
            <SettingsRow label={t('settings.general.language')}>
              <Select<LanguagePreference>
                aria-label={t('settings.general.language')}
                value={preferences.language}
                onChange={(language) => change({ language })}
                width="auto"
              >
                <SelectItem id="system">{t('settings.general.languageSystem')}</SelectItem>
                {LANGUAGE_CHOICES.map(([language, key]) => {
                  const name = t(key);
                  return (
                    <SelectItem key={language} id={language} textValue={name}>
                      {/* Named in its own language, so screen readers read it in that voice. */}
                      <span lang={languageTag(language)}>{name}</span>
                    </SelectItem>
                  );
                })}
              </Select>
            </SettingsRow>
            <SettingsRow label={t('settings.general.launchAtLogin')}>
              <Switch
                aria-label={t('settings.general.launchAtLogin')}
                isSelected={launchAtLogin ?? false}
                isDisabled={launchAtLogin === null}
                onChange={(enabled) => {
                  setLaunchAtLogin(enabled);
                  void host.setLaunchAtLogin(enabled);
                }}
              />
            </SettingsRow>
          </>
        )}
        <SettingsRow label={trayLabel}>
          <Switch
            aria-label={trayLabel}
            isSelected={preferences.menuBar}
            // The daemon turns hiding the Dock icon off with it: no way back otherwise.
            onChange={(menuBar) => change({ menuBar })}
          />
        </SettingsRow>
        {/* Windows takes the taskbar button away with the window already. */}
        {!windows && (
          <SettingsRow
            label={dockLabel}
            description={t('settings.general.hideDockIconDescription')}
            descriptionId={dockDescriptionId}
          >
            <Switch
              aria-label={dockLabel}
              aria-describedby={dockDescriptionId}
              isSelected={preferences.hideIconInBackground}
              // The daemon turns the menu bar icon on with it, as the description says.
              onChange={(hideIconInBackground) => change({ hideIconInBackground })}
            />
          </SettingsRow>
        )}
      </SettingsGroup>
      <SettingsGroup>
        <SettingsRow
          label={t('settings.general.idleStop')}
          description={t('settings.general.idleStopDescription')}
        >
          <Select<number>
            aria-label={t('settings.general.idleStop')}
            value={preferences.idleStopMinutes}
            onChange={(idleStopMinutes) => change({ idleStopMinutes })}
            width="auto"
          >
            {idleChoices.map((minutes) => {
              const label =
                minutes === 0
                  ? t('settings.general.idleNever')
                  : t('settings.general.idleMinutes', { minutes });
              return (
                <SelectItem key={minutes} id={minutes} textValue={label}>
                  {label}
                </SelectItem>
              );
            })}
          </Select>
        </SettingsRow>
        <SettingsRow label={t('settings.general.quitBehavior')}>
          <Select<QuitBehavior>
            aria-label={t('settings.general.quitBehavior')}
            value={preferences.quitBehavior}
            onChange={(quitBehavior) => change({ quitBehavior })}
            width="auto"
          >
            <SelectItem id="ask">{t('settings.general.quitAsk')}</SelectItem>
            <SelectItem id="keep">{t('settings.general.quitKeep')}</SelectItem>
            <SelectItem id="stop">{t('settings.general.quitStop')}</SelectItem>
          </Select>
        </SettingsRow>
      </SettingsGroup>
      <SettingsGroup>
        <SettingsRow
          label={copyLabel}
          description={t(
            windows
              ? 'settings.general.windows.copyFromLinuxDescription'
              : 'settings.general.copyFromLinuxDescription',
          )}
        >
          <Switch
            aria-label={copyLabel}
            isSelected={preferences.copyFromLinux}
            onChange={(copyFromLinux) => change({ copyFromLinux })}
          />
        </SettingsRow>
      </SettingsGroup>
      {/* Folders are picked on this computer, so a linked window has nothing to choose here. */}
      {!isLinked && <StorageGroup />}
    </div>
  );
}
