import { TriangleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { PresenceSwitchRow } from '@/features/phoneRemote/PresenceSwitchRow';
import type { DevAccess, DevStatus } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { InlineError } from '@/ui/InlineError';
import { SettingsGroup } from '@/ui/SettingsGroup';
import styles from './DeveloperSettings.module.css';
import { useDevModeSwitch } from './useDevModeSwitch';

const REQUIREMENTS = {
  signedOut: 'developer.mode.requirement.signedOut',
  checking: 'developer.mode.requirement.checking',
  unknown: 'developer.mode.requirement.unknown',
  notDeveloper: 'developer.mode.requirement.notDeveloper',
  suspended: 'developer.mode.requirement.suspended',
} as const satisfies Record<Exclude<DevAccess, 'developer'>, string>;

/**
 * The developer mode switch with what it risks. On waits for the system's verification; off
 * stops the plugins loaded from folders and keeps their data, which the notes under it say.
 */
export function DevModeGroup({ status }: { status: DevStatus }) {
  const { t } = useTranslation();
  const mode = useDevModeSwitch();
  const loaded = status.plugins.length;
  // Turning it off is always possible; turning it on only for a developer.
  const requirement = status.access === 'developer' ? undefined : t(REQUIREMENTS[status.access]);

  return (
    <div className={styles.modeGroup}>
      {status.turnedOff && !status.enabled && (
        <InlineError
          tone="warn"
          title={t('developer.mode.turnedOff.title')}
          hint={t(`developer.mode.turnedOff.${status.turnedOff}`)}
        />
      )}
      <SettingsGroup>
        <PresenceSwitchRow
          label={t('developer.mode.label')}
          description={t('developer.mode.description')}
          isSelected={status.enabled}
          presence={mode.presence}
          purpose="switch"
          requirement={requirement}
          onChange={(isOn) => void mode.change(isOn)}
        />
      </SettingsGroup>
      <Collapse isOpen={mode.error !== null}>
        {mode.error && <ErrorNotice error={mode.error} />}
      </Collapse>
      <ul className={styles.notes}>
        <li className={styles.warning}>
          <TriangleAlert aria-hidden="true" />
          {t('developer.mode.risk')}
        </li>
        {loaded > 0 && (
          <li>
            {status.enabled
              ? t('developer.mode.offReminder')
              : t('developer.mode.stopped', { count: loaded })}
          </li>
        )}
      </ul>
    </div>
  );
}
