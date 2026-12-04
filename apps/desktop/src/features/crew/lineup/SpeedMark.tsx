import { Zap } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { TeamMemberRef } from '@/ipc/types';
import { Tooltip } from '@/ui/Tooltip';
import { useAgentReading } from '../useRunsWith';
import { tierLabel } from './model/tiers';
import styles from './SpeedMark.module.css';

/** Two bolts for this one. */
const FASTEST = 'ultrafast';

/** A speed by its agent's own name, as far as that was read already: a card never asks for it. */
export function useTierLabel(worker: TeamMemberRef, tier: string | null): string | null {
  const { options } = useAgentReading(worker);
  return tier === null ? null : tierLabel(tier, options);
}

/** The card runs faster than standard: a small bolt, its name on hover. */
export function SpeedMark({
  tier,
  label,
  onPress,
}: {
  tier: string;
  label: string;
  onPress: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Tooltip content={label} placement="top">
      <Button
        className={styles.mark}
        aria-label={t('crewLineup.speed.is', { tier: label })}
        excludeFromTabOrder
        onPress={onPress}
      >
        <Zap aria-hidden="true" />
        {tier === FASTEST && <Zap aria-hidden="true" />}
      </Button>
    </Tooltip>
  );
}
