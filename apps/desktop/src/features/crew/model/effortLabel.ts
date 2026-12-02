import type { TFunction } from 'i18next';

/** Effort names with words of their own; any other value shows as it is. */
export const NAMED_EFFORTS = ['minimal', 'low', 'medium', 'high', 'xhigh', 'max', 'ultra'] as const;

type NamedEffort = (typeof NAMED_EFFORTS)[number];

const isNamed = (effort: string): effort is NamedEffort =>
  (NAMED_EFFORTS as readonly string[]).includes(effort);

export function effortLabel(effort: string, t: TFunction): string {
  return isNamed(effort) ? t(`crewLineup.effort.${effort}`) : effort;
}
