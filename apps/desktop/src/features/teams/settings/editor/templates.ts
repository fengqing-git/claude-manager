import type { TeamColor, TeamRoleIcon, WorkKind } from '@/ipc/types';

/** Roles to start from (docs/role-teams.md〈介面〉); their words are under `teamsPresets.templates`. */
export interface RoleTemplate {
  id: 'security' | 'performance' | 'data' | 'translate' | 'writing' | 'marketing';
  icon: TeamRoleIcon;
  color: TeamColor;
  model: string;
  effort: string;
  /** The kinds of work it covers, its main kind first. */
  kinds: readonly WorkKind[];
}

export const ROLE_TEMPLATES: readonly RoleTemplate[] = [
  {
    id: 'security',
    icon: 'security',
    color: 'red',
    model: 'opus',
    effort: 'xhigh',
    kinds: ['review'],
  },
  {
    id: 'performance',
    icon: 'performance',
    color: 'orange',
    model: 'opus',
    effort: 'high',
    kinds: ['performance', 'algorithm'],
  },
  {
    id: 'data',
    icon: 'data',
    color: 'indigo',
    model: 'opus',
    effort: 'high',
    kinds: ['data', 'research'],
  },
  {
    id: 'translate',
    icon: 'translate',
    color: 'teal',
    model: 'sonnet',
    effort: 'medium',
    kinds: ['docs'],
  },
  {
    id: 'writing',
    icon: 'writing',
    color: 'violet',
    model: 'sonnet',
    effort: 'medium',
    kinds: ['docs', 'long_context'],
  },
  {
    id: 'marketing',
    icon: 'marketing',
    color: 'pink',
    model: 'sonnet',
    effort: 'medium',
    kinds: ['docs'],
  },
];
