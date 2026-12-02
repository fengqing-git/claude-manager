import { SelectionIndicator, ToggleButton, ToggleButtonGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { AgentTier } from '@/ipc/types';
import { Tooltip } from '@/ui/Tooltip';
import { STANDARD_TIER, usesMore } from '../model/tiers';
import styles from './SpeedControl.module.css';

const FOLLOW = '__follow__';

function Choice({ id, label, about }: { id: string; label: string; about?: string[] }) {
  return (
    <Tooltip
      content={
        <span className={styles.tip}>
          {about?.map((line) => (
            <span key={line}>{line}</span>
          ))}
        </span>
      }
      placement="top"
      isDisabled={!about || about.length === 0}
    >
      <ToggleButton id={id} className={styles.choice}>
        <SelectionIndicator className={styles.thumb} />
        <span className={styles.label}>{label}</span>
      </ToggleButton>
    </Tooltip>
  );
}

/** Codex's speed for a card: what Codex is set to, the standard one, or one its model lists. */
export function SpeedControl({
  tiers,
  value,
  onChange,
}: {
  tiers: readonly AgentTier[];
  /** `undefined` follows Codex. */
  value: string | undefined;
  onChange: (tier: string | undefined) => void;
}) {
  const { t } = useTranslation();
  const isListed = value === STANDARD_TIER || tiers.some((tier) => tier.id === value);
  return (
    <div className={styles.speed}>
      <span className={styles.name} aria-hidden="true">
        {t('crewLineup.editor.tier')}
      </span>
      <ToggleButtonGroup
        aria-label={t('crewLineup.editor.tier')}
        className={styles.group}
        selectionMode="single"
        disallowEmptySelection
        selectedKeys={[value !== undefined && isListed ? value : FOLLOW]}
        onSelectionChange={(keys) => {
          const [key] = keys;
          if (key !== undefined) onChange(key === FOLLOW ? undefined : String(key));
        }}
      >
        <Choice id={FOLLOW} label={t('crewLineup.speed.follow')} />
        <Choice id={STANDARD_TIER} label={t('crewLineup.speed.standard')} />
        {tiers.map((tier) => (
          <Choice
            key={tier.id}
            id={tier.id}
            label={tier.label}
            about={[
              ...(tier.description ? [tier.description] : []),
              ...(usesMore(tier.description) ? [t('crewLineup.speed.usesMore')] : []),
            ]}
          />
        ))}
      </ToggleButtonGroup>
    </div>
  );
}
