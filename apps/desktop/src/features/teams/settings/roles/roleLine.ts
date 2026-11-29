import type { TFunction } from 'i18next';
import { MORE_MODELS, mainModels } from '@/features/claudeChat/modelCatalog';
import type { TeamRole } from '@/ipc/types';

/** The models a role may name, as the chat's picker lists them before `/model` is read. */
export const ROLE_MODELS = [...mainModels([], []), ...MORE_MODELS];

/** What the role puts into its members' instructions: its own words, else its preset's. */
export function dutyOf(role: Pick<TeamRole, 'duty' | 'preset'>, t: TFunction): string {
  if (role.duty !== undefined) return role.duty;
  return role.preset ? t(`teamsPresets.${role.preset}.duty`) : '';
}
