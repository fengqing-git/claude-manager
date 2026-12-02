// Codex's speeds: what a card follows when it names none, the standard one, and those a model
// lists by its own names.
import type { AgentOptions, CrewMember, CrewWorker } from '@/ipc/types';
import { nameOfTier, STANDARD_TIER } from '../../model/tiers';

export { STANDARD_TIER };

/** A speed by the name its agent gives it. */
export function tierLabel(tier: string, options?: AgentOptions): string {
  for (const model of options?.models ?? []) {
    const listed = model.tiers?.find((each) => each.id === tier);
    if (listed) return listed.label;
  }
  return nameOfTier(tier);
}

/** The speed above the standard one a card asks for; null when it follows Codex or takes none. */
export function speedOf(
  member: Pick<CrewMember, 'tier'>,
  worker: Pick<CrewWorker, 'kind'> | null | undefined,
): string | null {
  if (worker?.kind !== 'codex') return null;
  return member.tier === undefined || member.tier === STANDARD_TIER ? null : member.tier;
}

/** Whether a speed's own description says it uses the plan up faster. */
export function usesMore(description: string | undefined): boolean {
  return /\b(usage|credits?|quota|limits?)\b/i.test(description ?? '');
}
