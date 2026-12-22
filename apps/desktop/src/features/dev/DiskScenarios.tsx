import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { DISK_REFUSALS, DISK_SCENES, type MockDiskRefusal } from '@/ipc/mock/disks';
import type { MockScenarios } from '@/ipc/mock/scenarios';
import { Button } from '@/ui/Button';
import { Select, SelectItem } from '@/ui/Select';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';

type Scene = (typeof DISK_SCENES)[number];

/**
 * Where accounts' sandboxes are: every state the mock can start from (same as `?disks=` in the
 * preview), and every reason the next folder picked can be refused for.
 */
export function DiskScenarios({ scenarios }: { scenarios: MockScenarios }) {
  const { t } = useTranslation();
  const sceneId = useId();
  const refusalId = useId();
  const [scene, setScene] = useState<Scene>('external');
  const [refusal, setRefusal] = useState<MockDiskRefusal>('not_enough_space');
  return (
    <SettingsGroup title={t('dev.disks.title')}>
      <SettingsRow label={t('dev.disks.scene')} labelId={sceneId}>
        <Select<Scene> aria-labelledby={sceneId} width="auto" value={scene} onChange={setScene}>
          {DISK_SCENES.map((each) => (
            <SelectItem key={each} id={each}>
              {t(`dev.disks.scenes.${each}`)}
            </SelectItem>
          ))}
        </Select>
        <Button size="small" onPress={() => scenarios.disks(scene)}>
          {t('dev.run')}
        </Button>
      </SettingsRow>
      <SettingsRow label={t('dev.disks.refusal')} labelId={refusalId}>
        <Select<MockDiskRefusal>
          aria-labelledby={refusalId}
          width="auto"
          value={refusal}
          onChange={setRefusal}
        >
          {DISK_REFUSALS.map((reason) => (
            <SelectItem key={reason} id={reason}>
              {reason}
            </SelectItem>
          ))}
        </Select>
        <Button size="small" onPress={() => scenarios.disks(`refuse:${refusal}`)}>
          {t('dev.run')}
        </Button>
      </SettingsRow>
    </SettingsGroup>
  );
}
