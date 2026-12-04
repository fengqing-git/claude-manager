import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { toApiError } from '@/ipc/errors';
import { useClaudeLaunchOptions } from '@/ipc/queries';
import type { ClaudeLaunchOption, InstanceView } from '@/ipc/types';
import { SettingsGroup } from '@/ui/SettingsGroup';
import { useGuestBrowser } from '../../browser/guestBrowser';
import { usePendingInstancePatch } from '../usePendingInstancePatch';
import { ChromeExtensionPanel } from './ChromeExtensionPanel';
import { LaunchOptionRow } from './LaunchOptionRow';
import { withOption } from './launchOptions';
import { RiskyOptionDialog } from './RiskyOptionDialog';

/** The option that needs the Claude extension in the account's browser. */
const CHROME = 'chrome';

/**
 * Claude Code flags this account adds to every new `claude` session, one switch per entry of
 * the daemon's catalog. Sessions already running keep the flags they started with.
 */
export function LaunchOptionsGroup({
  view,
  onChange,
}: {
  view: InstanceView;
  onChange: (claudeOptions: string[]) => void;
}) {
  const { t } = useTranslation();
  const catalog = useClaudeLaunchOptions();
  const pending = usePendingInstancePatch()(view.instance.id);
  const enabled = pending.claudeOptions ?? view.instance.claudeOptions;
  // Each change replaces the whole set, so the next one waits until this one is settled.
  const isSaving = pending.claudeOptions != null;
  const [asking, setAsking] = useState<ClaudeLaunchOption | null>(null);
  const [isAsking, setIsAsking] = useState(false);

  // Claude in Chrome needs the extension in the account browser, which the team browser replaces:
  // it is not offered then, only shown while still on so that it can be turned off.
  const isGuest = useGuestBrowser();

  const turn = (option: ClaudeLaunchOption, isOn: boolean) =>
    onChange(withOption(enabled, option.id, isOn));

  const toggle = (option: ClaudeLaunchOption, isOn: boolean) => {
    if (isOn && option.isRisky) {
      setAsking(option);
      setIsAsking(true);
    } else {
      turn(option, isOn);
    }
  };

  if (!catalog.data) {
    return catalog.error ? (
      <ErrorNotice error={toApiError(catalog.error)} instanceId={view.instance.id} />
    ) : null;
  }
  return (
    <>
      <SettingsGroup
        title={t('accountSettings.launchOptions.title')}
        footer={t('accountSettings.launchOptions.footer')}
      >
        {catalog.data.map((option) => {
          const isOn = enabled.includes(option.id);
          if (isGuest && option.id === CHROME && !isOn) return null;
          return (
            <LaunchOptionRow
              key={option.id}
              option={option}
              isOn={isOn}
              isReadOnly={isSaving}
              onChange={(next) => toggle(option, next)}
            >
              {option.id === CHROME && !isGuest && (
                <ChromeExtensionPanel instance={view.instance.id} isOn={isOn} />
              )}
            </LaunchOptionRow>
          );
        })}
      </SettingsGroup>
      {asking && (
        <RiskyOptionDialog
          option={asking}
          isOpen={isAsking}
          onOpenChange={setIsAsking}
          onConfirm={() => turn(asking, true)}
        />
      )}
    </>
  );
}
