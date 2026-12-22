import type { TFunction } from 'i18next';
import { capitalized } from '@/features/claudeChat/modelCatalog';

/** Effort names with words of their own; any other reads as it is spelled, `turbo` as Turbo. */
export const NAMED_EFFORTS = [
  'none',
  'off',
  'minimal',
  'low',
  'medium',
  'high',
  'xhigh',
  'max',
  'ultra',
] as const;

type NamedEffort = (typeof NAMED_EFFORTS)[number];

const isNamed = (effort: string): effort is NamedEffort =>
  (NAMED_EFFORTS as readonly string[]).includes(effort);

export function effortLabel(effort: string, t: TFunction): string {
  return isNamed(effort) ? t(`crewLineup.effort.${effort}`) : capitalized(effort);
}
