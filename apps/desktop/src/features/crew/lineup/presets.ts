// The duties the 「＋」 menu offers, each with its picture; 自訂 starts blank.
import type { TeamColor, TeamRoleIcon } from '@/ipc/types';

export const PRESET_IDS = [
  'frontend',
  'backend',
  'design',
  'test',
  'research',
  'review',
  'debug',
  'docs',
  'operations',
  'product',
  'architecture',
  'custom',
] as const;

export type PresetId = (typeof PRESET_IDS)[number];

export const PRESET_LOOK: Readonly<Record<PresetId, { icon: TeamRoleIcon; color: TeamColor }>> = {
  frontend: { icon: 'code', color: 'blue' },
  backend: { icon: 'operations', color: 'indigo' },
  design: { icon: 'design', color: 'pink' },
  test: { icon: 'test', color: 'green' },
  research: { icon: 'research', color: 'teal' },
  review: { icon: 'review', color: 'amber' },
  debug: { icon: 'debug', color: 'red' },
  docs: { icon: 'docs', color: 'slate' },
  operations: { icon: 'performance', color: 'orange' },
  product: { icon: 'product', color: 'violet' },
  architecture: { icon: 'architecture', color: 'indigo' },
  custom: { icon: 'acceptance', color: 'slate' },
};
