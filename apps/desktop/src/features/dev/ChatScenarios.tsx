import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { forgetFolderPrefs } from '@/features/claudeChat/prefs/folderPrefs';
import type { MockChatSwitchState } from '@/ipc/mock/chatSwitches';
import { MOCK_NEWER_MODELS } from '@/ipc/mock/claudeModels';
import type { MockScenarios } from '@/ipc/mock/scenarios';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { Switch } from '@/ui/Switch';

/** A lasting mock switch: on while the mock is in the state it names. */
interface SwitchItem {
  label: string;
  isOn: (state: MockChatSwitchState) => boolean;
  set: (isOn: boolean) => void;
}

interface RunItem {
  label: string;
  run: () => void;
}

function RunRows({ items }: { items: RunItem[] }) {
  const { t } = useTranslation();
  return items.map((item) => (
    <SettingsRow key={item.label} label={item.label}>
      <Button size="small" onPress={item.run}>
        {t('dev.run')}
      </Button>
    </SettingsRow>
  ));
}

function SwitchRow({
  item,
  state,
  onChanged,
}: {
  item: SwitchItem;
  state: MockChatSwitchState;
  onChanged: () => void;
}) {
  const labelId = useId();
  return (
    <SettingsRow label={item.label} labelId={labelId}>
      <Switch
        aria-labelledby={labelId}
        isSelected={item.isOn(state)}
        onChange={(isOn) => {
          item.set(isOn);
          onChanged();
        }}
      />
    </SettingsRow>
  );
}

/** What to type in a mock chat tab, and what its conversation does next. */
function ChatScripts({ scenarios }: { scenarios: MockScenarios }) {
  const { t } = useTranslation();
  const words = [
    t('dev.chatSlow'),
    t('dev.chatVerySlow'),
    t('dev.chatTools'),
    t('dev.chatPermission'),
    t('dev.chatQuestion'),
    t('dev.chatCode'),
    t('dev.chatPlan'),
  ];
  const actions: RunItem[] = [
    { label: t('dev.chatRelaunchFails'), run: () => scenarios.failNextRelaunch() },
    { label: t('dev.chatPastQuick'), run: () => scenarios.resumedPast('quick') },
    { label: t('dev.chatPastReading'), run: () => scenarios.resumedPast('reading') },
    { label: t('dev.chatPastFails'), run: () => scenarios.resumedPast('failsOnce') },
    { label: t('dev.chatNewerModels'), run: () => scenarios.claudeCodeOffers(MOCK_NEWER_MODELS) },
    { label: t('dev.chatForgetFolders'), run: () => forgetFolderPrefs() },
  ];
  return (
    <SettingsGroup title={t('dev.chatScripts')}>
      {words.map((label) => (
        <SettingsRow key={label} label={label} />
      ))}
      <RunRows items={actions} />
    </SettingsGroup>
  );
}

/** One-off failures of the `@` list, drops, and the lasting switches of the CLI and billing. */
function ChatSwitches({ scenarios }: { scenarios: MockScenarios }) {
  const { t } = useTranslation();
  const [state, setState] = useState(() => scenarios.chatSwitches());
  const actions: RunItem[] = [
    { label: t('dev.chatFilesFail'), run: () => scenarios.failNextFileList() },
    { label: t('dev.chatFilesPartial'), run: () => scenarios.partialNextFileList() },
    { label: t('dev.chatDropShared'), run: () => scenarios.dropFiles('shared') },
    { label: t('dev.chatDropOutside'), run: () => scenarios.dropFiles('outside') },
    { label: t('dev.chatDropImage'), run: () => scenarios.dropFiles('image') },
  ];
  const switches: SwitchItem[] = [
    {
      label: t('dev.chatFastRefused'),
      isOn: (now) => now.fastMode === 'refused',
      set: (isOn) => scenarios.fastMode(isOn ? 'refused' : 'ok'),
    },
    {
      label: t('dev.chatFastSilent'),
      isOn: (now) => now.fastMode === 'silent',
      set: (isOn) => scenarios.fastMode(isOn ? 'silent' : 'ok'),
    },
    {
      label: t('dev.chatStyleLocked'),
      isOn: (now) => now.outputStyles === 'locked',
      set: (isOn) => scenarios.outputStyles(isOn ? 'locked' : 'ok'),
    },
    {
      label: t('dev.chatStylePartial'),
      isOn: (now) => now.outputStyles === 'partial',
      set: (isOn) => scenarios.outputStyles(isOn ? 'partial' : 'ok'),
    },
    {
      label: t('dev.chatBilledByUsage'),
      isOn: (now) => now.isBilledByUsage,
      set: (isOn) => scenarios.billedByUsage(isOn),
    },
  ];
  return (
    <SettingsGroup title={t('dev.chatBatch2')}>
      <RunRows items={actions} />
      {switches.map((item) => (
        <SwitchRow
          key={item.label}
          item={item}
          state={state}
          onChanged={() => setState(scenarios.chatSwitches())}
        />
      ))}
    </SettingsGroup>
  );
}

/** The developer page's chat groups: the mock chat tabs' scripts and switches. */
export function ChatScenarios({ scenarios }: { scenarios: MockScenarios }) {
  return (
    <>
      <ChatScripts scenarios={scenarios} />
      <ChatSwitches scenarios={scenarios} />
    </>
  );
}
