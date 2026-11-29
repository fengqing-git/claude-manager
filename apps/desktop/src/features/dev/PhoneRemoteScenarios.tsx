import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { chatEngineFromUrl, MOCK_CHAT_ENGINES, type MockChatEngine } from '@/ipc/mock/chatService';
import { MOCK_REMOTE_SCENARIOS } from '@/ipc/mock/remote';
import {
  MOCK_PRESENCE_ANSWERS,
  type MockPresenceAnswer,
  presenceFromUrl,
} from '@/ipc/mock/remotePresence';
import type { MockScenarios } from '@/ipc/mock/scenarios';
import { Button } from '@/ui/Button';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';

/**
 * 「手機遙控」 on the developer page: every state the mock can start from, what a phone does
 * next, whether the server signs phones out, what the system's verification answers, and what
 * decides the new conversation engine phones need. Same as `?phoneRemote=`, `?presence=` and
 * `?chatEngine=` in the preview.
 */
export function PhoneRemoteScenarios({ scenarios }: { scenarios: MockScenarios }) {
  const { t } = useTranslation();
  const switchId = useId();
  const presenceId = useId();
  const engineId = useId();
  const [signOutFails, setSignOutFails] = useState(false);
  const [presence, setPresence] = useState<MockPresenceAnswer>(presenceFromUrl);
  const [engine, setEngine] = useState<MockChatEngine>(chatEngineFromUrl);
  const actions = [
    { label: t('dev.phone.scans'), run: () => scenarios.phoneScans() },
    { label: t('dev.phone.scansAgain'), run: () => scenarios.secondPhoneScans() },
    { label: t('dev.phone.withdraws'), run: () => scenarios.phoneWithdraws() },
    { label: t('dev.phone.timesOut'), run: () => scenarios.phoneRequestTimesOut() },
    { label: t('dev.phone.connects'), run: () => scenarios.phoneConnects() },
    { label: t('dev.phone.signsIn'), run: () => scenarios.newPhoneSignsIn() },
  ];
  return (
    <SettingsGroup title={t('dev.phoneRemote')}>
      {MOCK_REMOTE_SCENARIOS.map((scenario) => (
        <SettingsRow key={scenario} label={t(`dev.phone.scenarios.${scenario}`)}>
          <Button size="small" onPress={() => scenarios.phoneRemote(scenario)}>
            {t('dev.run')}
          </Button>
        </SettingsRow>
      ))}
      {actions.map((item) => (
        <SettingsRow key={item.label} label={item.label}>
          <Button size="small" onPress={item.run}>
            {t('dev.run')}
          </Button>
        </SettingsRow>
      ))}
      <SettingsRow label={t('dev.phone.signOutFails')} labelId={switchId}>
        <Switch
          aria-labelledby={switchId}
          isSelected={signOutFails}
          onChange={(fails) => {
            scenarios.failPhoneSignOuts(fails);
            setSignOutFails(fails);
          }}
        />
      </SettingsRow>
      <SettingsRow label={t('dev.phone.presence')} labelId={presenceId}>
        <Select<MockPresenceAnswer>
          aria-labelledby={presenceId}
          width="auto"
          value={presence}
          onChange={(answer) => {
            scenarios.presenceAnswers(answer);
            setPresence(answer);
          }}
        >
          {MOCK_PRESENCE_ANSWERS.map((answer) => (
            <SelectItem key={answer} id={answer}>
              {t(`dev.phone.presenceAnswers.${answer}`)}
            </SelectItem>
          ))}
        </Select>
      </SettingsRow>
      <SettingsRow label={t('dev.phone.chatEngine')} labelId={engineId}>
        <Select<MockChatEngine>
          aria-labelledby={engineId}
          width="auto"
          value={engine}
          onChange={(state) => {
            scenarios.chatEngine(state);
            setEngine(state);
          }}
        >
          {MOCK_CHAT_ENGINES.map((state) => (
            <SelectItem key={state} id={state}>
              {t(`dev.phone.chatEngines.${state}`)}
            </SelectItem>
          ))}
        </Select>
      </SettingsRow>
    </SettingsGroup>
  );
}
