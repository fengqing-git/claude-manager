/** Asks for the standard speed whatever Codex is set to (cm-proto's `STANDARD_TIER`). */
export const STANDARD_TIER = 'default';

/** Codex's own names for the speeds it lists. */
const NAMES: Readonly<Record<string, string>> = { priority: 'Fast', ultrafast: 'Ultrafast' };

/** A speed by Codex's own name for it. */
export function nameOfTier(tier: string): string {
  return NAMES[tier] ?? `${tier.charAt(0).toUpperCase()}${tier.slice(1)}`;
}

/** A speed above the standard one, by its name; null for the standard one or none named. */
export function tierLabel(tier: string | undefined): string | null {
  return !tier || tier === STANDARD_TIER ? null : nameOfTier(tier);
}
