import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { MOCK_GRANT_ENDS, type MockGrantEnd } from '@/ipc/mock/grantSamples';
import { MOCK_GRANT_SCENARIOS } from '@/ipc/mock/grants';
import type { MockScenarios } from '@/ipc/mock/scenarios';
import { Button } from '@/ui/Button';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';

const STEPS = ['ask', 'connect', 'disconnect'] as const;

/**
 * A plugin's session on this computer for someone else: every state the mock can start from
 * (same as `?grants=` in the preview), what happens next, and every way it ends.
 */
export function GrantScenarios({ scenarios }: { scenarios: MockScenarios }) {
  const { t } = useTranslation();
  const reasonId = useId();
  const [reason, setReason] = useState<MockGrantEnd>('byPlugin');
  return (
    <SettingsGroup title={t('dev.grants.title')}>
      {MOCK_GRANT_SCENARIOS.map((scenario) => (
        <SettingsRow key={scenario} label={t(`dev.grants.scenarios.${scenario}`)}>
          <Button size="small" onPress={() => scenarios.grants(scenario)}>
            {t('dev.run')}
          </Button>
        </SettingsRow>
      ))}
      {STEPS.map((step) => (
        <SettingsRow key={step} label={t(`dev.grants.steps.${step}`)}>
          <Button size="small" onPress={() => scenarios.grantStep(step)}>
            {t('dev.run')}
          </Button>
        </SettingsRow>
      ))}
      <SettingsRow label={t('dev.grants.ends')} labelId={reasonId}>
        <Select<MockGrantEnd>
          aria-labelledby={reasonId}
          width="auto"
          value={reason}
          onChange={setReason}
        >
          {MOCK_GRANT_ENDS.map((end) => (
            <SelectItem key={end} id={end}>
              {t(`grants.reason.${end}`)}
            </SelectItem>
          ))}
        </Select>
        <Button size="small" onPress={() => scenarios.grantEnds(reason)}>
          {t('dev.run')}
        </Button>
      </SettingsRow>
    </SettingsGroup>
  );
}
