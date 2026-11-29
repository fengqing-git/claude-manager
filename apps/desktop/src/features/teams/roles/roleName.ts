import type { TFunction } from 'i18next';
import type { Team, TeamColor, TeamRole } from '@/ipc/types';

export const LEAD_ROLE = 'lead';

/** A role's name: the person's own, else its preset's in the interface's language. */
export function roleName(role: Pick<TeamRole, 'name' | 'preset'>, t: TFunction): string {
  if (role.name) return role.name;
  return role.preset ? t(`teamsPresets.${role.preset}.name`) : '';
}

/** A short line under a role's name: its preset's summary, else the start of its duty. */
export function roleSummary(role: Pick<TeamRole, 'duty' | 'preset'>, t: TFunction): string {
  if (role.preset && role.duty === undefined) return t(`teamsPresets.${role.preset}.summary`);
  const duty = role.duty ?? '';
  const first = duty.split(/[。.\n]/u)[0]?.trim() ?? '';
  return first.length > 24 ? `${first.slice(0, 23)}…` : first;
}

/** The role's whole duty: what it says, or its preset's. */
export function roleDuty(role: Pick<TeamRole, 'duty' | 'preset'>, t: TFunction): string {
  if (role.duty !== undefined) return role.duty;
  return role.preset ? t(`teamsPresets.${role.preset}.duty`) : '';
}

export function roleOf(team: Team | undefined, id: string | undefined): TeamRole | undefined {
  return id === undefined ? undefined : team?.roles.find((role) => role.id === id);
}

/** The color a role's words and marks take: its avatar's, slate for a picture. */
export function colorOf(role: Pick<TeamRole, 'avatar'> | undefined): TeamColor {
  return role && role.avatar.kind !== 'image' ? role.avatar.color : 'slate';
}

/** Its color as the three tokens a role's mark uses, for a `style`. */
export function roleInks(role: Pick<TeamRole, 'avatar'> | undefined): Record<string, string> {
  const color = colorOf(role);
  return {
    '--role-ink': `var(--team-color-${color}-ink)`,
    '--role-text': `var(--team-color-${color}-text)`,
    '--role-tint': `var(--team-color-${color}-tint)`,
  };
}
