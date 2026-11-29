import { Lock } from 'lucide-react';
import { type ReactNode, useId } from 'react';
import { SettingsRow } from '@/ui/SettingsGroup';
import { Spinner } from '@/ui/Spinner';
import { Switch } from '@/ui/Switch';
import { PresenceNote } from './PresenceNote';
import styles from './PresenceSwitchRow.module.css';
import type { PresencePurpose, PresenceState } from './presence';

export interface PresenceSwitchRowProps {
  label: ReactNode;
  description?: ReactNode;
  isSelected: boolean;
  /** The system's verification under way, or why it let nothing through; null otherwise. */
  presence: PresenceState | null;
  purpose: PresencePurpose;
  onChange: (isOn: boolean) => void;
  /**
   * Why the switch can't go on yet, such as the one it builds on being off: while it is off,
   * the switch is unavailable and this says what to turn on first.
   */
  requirement?: ReactNode;
  /** Before the switch, such as the button that fixes a paused connection. */
  accessory?: ReactNode;
  switchClassName?: string;
}

/**
 * A switch whose 「on」 the daemon gives only once the system verified the person. Meanwhile it
 * stays where it was, spins and takes no presses; the note under the row says what is going
 * on, and why nothing changed when the verification let nothing through.
 */
export function PresenceSwitchRow({
  label,
  description,
  isSelected,
  presence,
  purpose,
  onChange,
  requirement,
  accessory,
  switchClassName,
}: PresenceSwitchRowProps) {
  const labelId = useId();
  const descriptionId = useId();
  const noteId = useId();
  const isWaiting = presence?.kind === 'waiting';
  const isUnavailable = Boolean(requirement) && !isSelected;
  const hasDescription = Boolean(description) || isUnavailable;
  const describedBy = [hasDescription ? descriptionId : null, presence ? noteId : null]
    .filter(Boolean)
    .join(' ');

  return (
    <>
      <SettingsRow
        label={<span className={isUnavailable ? styles.unavailable : undefined}>{label}</span>}
        labelId={labelId}
        description={
          hasDescription ? (
            <>
              {description && <span className={styles.what}>{description}</span>}
              {isUnavailable && (
                <span className={styles.requirement}>
                  <Lock aria-hidden="true" />
                  {requirement}
                </span>
              )}
            </>
          ) : undefined
        }
        descriptionId={descriptionId}
        aria-busy={isWaiting || undefined}
      >
        {accessory}
        {isWaiting && <Spinner size="small" className={styles.pending} />}
        <Switch
          className={switchClassName}
          aria-labelledby={labelId}
          aria-describedby={describedBy || undefined}
          isSelected={isSelected}
          isReadOnly={isWaiting}
          isDisabled={isUnavailable}
          onChange={onChange}
        />
      </SettingsRow>
      {presence && (
        <SettingsRow id={noteId} className={styles.noteRow}>
          <PresenceNote state={presence} purpose={purpose} />
        </SettingsRow>
      )}
    </>
  );
}
