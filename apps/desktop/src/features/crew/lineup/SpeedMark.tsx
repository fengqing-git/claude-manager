import { useQuery } from '@tanstack/react-query';
import { Zap } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useHostAgents } from '@/ipc/queries';
import { queryKeys } from '@/ipc/queryKeys';
import type { TeamMemberRef } from '@/ipc/types';
import { Tooltip } from '@/ui/Tooltip';
import { tierLabel } from './model/tiers';
import styles from './SpeedMark.module.css';

/** Two bolts for this one. */
const FASTEST = 'ultrafast';

/** A speed by its agent's own name, as far as that was read already: a card never asks for it. */
export function useTierLabel(worker: TeamMemberRef, tier: string | null): string | null {
  const daemon = useDaemon();
  const { data: agents } = useHostAgents();
  const agent = 'agent' in worker ? agents?.find((each) => each.id === worker.agent) : undefined;
  const kind = agent?.kind ?? 'custom';
  const program = agent?.program ?? '';
  const { data: options } = useQuery({
    queryKey: queryKeys.agentOptions(kind, program),
    queryFn: () => daemon.call('team.agentOptions', { kind, program, refresh: false }),
    enabled: false,
  });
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
