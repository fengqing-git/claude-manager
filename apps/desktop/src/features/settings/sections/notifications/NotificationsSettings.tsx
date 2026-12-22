import { useTranslation } from 'react-i18next';
import shared from '@/features/settings/sections/settings.module.css';
import { usePreferenceChoices } from '@/features/settings/sections/usePreferenceChoices';
import type { PreferencesPatch } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { QuietRow } from './QuietRow';
import { SwitchRow } from './SwitchRow';

/** What a card can be about, each with a switch of its own. */
const KINDS = ['needsYou', 'finished', 'failed', 'computer', 'plugins'] as const;

/**
 * 「設定 › 通知」: the small window of cards at the corner of this computer's screen. First its
 * switch, then quiet time, what the cards are about and how they look, all folded away while
 * the window is off.
 */
export function NotificationsSettings() {
  const { t } = useTranslation();
  const { preferences, change } = usePreferenceChoices();
  if (!preferences) return null;
  const { notices } = preferences;
  const set = (patch: PreferencesPatch['notices']) => change({ notices: patch });

  return (
    <div className={shared.stack}>
      <SettingsGroup>
        <SwitchRow
          label={t('settings.notifications.isOn')}
          note={t('settings.notifications.isOnNote')}
          isOn={notices.isOn}
          onChange={(isOn) => set({ isOn })}
        />
      </SettingsGroup>
      <Collapse isOpen={notices.isOn} gap="20px">
        <div className={shared.stack}>
          <SettingsGroup>
            <QuietRow quietUntil={notices.quietUntil} />
          </SettingsGroup>
          <SettingsGroup title={t('settings.notifications.kinds.title')}>
            {KINDS.map((kind) => (
              <SwitchRow
                key={kind}
                label={t(`settings.notifications.kinds.${kind}`)}
                note={t(`settings.notifications.kinds.${kind}Note`)}
                isOn={notices[kind]}
                onChange={(isOn) => set({ [kind]: isOn })}
              />
            ))}
          </SettingsGroup>
          <SettingsGroup title={t('settings.notifications.cards.title')}>
            <SwitchRow
              label={t('settings.notifications.cards.showsContent')}
              note={t('settings.notifications.cards.showsContentNote')}
              isOn={notices.showsContent}
              onChange={(showsContent) => set({ showsContent })}
            />
            <SwitchRow
              label={t('settings.notifications.cards.sound')}
              isOn={notices.sound}
              onChange={(sound) => set({ sound })}
            />
          </SettingsGroup>
        </div>
      </Collapse>
    </div>
  );
}
