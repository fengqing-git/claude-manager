import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  MOCK_AUTHORIZATION_ENDS,
  MOCK_ENGINE_CASES,
  type MockAuthorizationEnd,
} from '@/ipc/mock/engines';
import type { MockScenarios } from '@/ipc/mock/scenarios';
import { Button } from '@/ui/Button';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';

/**
 * 「對話引擎」 on the developer page: how Personal's two sign-ins stand and how authorizations go.
 * Same as `?engines=` and `?engineAuth=` in the preview.
 */
export function EngineScenarios({ scenarios }: { scenarios: MockScenarios }) {
  const { t } = useTranslation();
  const endId = useId();
  const [end, setEnd] = useState<MockAuthorizationEnd>('done');
  return (
    <SettingsGroup title={t('engine.dev.title')}>
      {MOCK_ENGINE_CASES.map((which) => (
        <SettingsRow key={which} label={t(`engine.dev.cases.${which}`)}>
          <Button size="small" onPress={() => scenarios.engines(2, which)}>
            {t('dev.run')}
          </Button>
        </SettingsRow>
      ))}
      <SettingsRow label={t('engine.dev.end')} labelId={endId}>
        <Select<MockAuthorizationEnd>
          aria-labelledby={endId}
          value={end}
          width="auto"
          onChange={(next) => {
            setEnd(next);
            scenarios.authorizationEnds(next);
          }}
        >
          {MOCK_AUTHORIZATION_ENDS.map((each) => (
            <SelectItem key={each} id={each}>
              {t(`engine.dev.ends.${each}`)}
            </SelectItem>
          ))}
        </Select>
      </SettingsRow>
    </SettingsGroup>
  );
}
