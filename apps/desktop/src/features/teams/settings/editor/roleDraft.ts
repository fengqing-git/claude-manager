// A role as the editor holds it while the person shapes it: each kind of avatar keeps its own
// choice, so trying another kind loses nothing, and the words are checked against the daemon's
// limits before anything is sent.
import type { TFunction } from 'i18next';
import type { Picture } from '@/features/accounts/avatar/pictureFile';
import type { CropRect } from '@/features/avatarCrop/avatarCrop';
import { roleName } from '@/features/teams/roles/roleName';
import type {
  NewTeamRole,
  TeamColor,
  TeamRole,
  TeamRoleAvatar,
  TeamRoleIcon,
  TeamRoleRules,
  UpdateTeamRole,
  WorkKind,
} from '@/ipc/types';
import { kindsOf } from '../../dispatch/defaults';
import {
  byteLength,
  charLength,
  MAX_ROLE_DUTY_BYTES,
  MAX_ROLE_MONOGRAM_CHARS,
  MAX_ROLE_NAME_CHARS,
} from '../limits';
import { dutyOf } from '../roles/roleLine';

export type AvatarKind = TeamRoleAvatar['kind'];

/** A picture chosen in this editor: the file as read, the square picked, and how it looks. */
export interface ChosenPicture {
  picture: Picture;
  rect: CropRect;
  /** A PNG of the square, for the preview only. */
  preview: string;
}

export interface RoleDraft {
  kind: AvatarKind;
  icon: TeamRoleIcon;
  color: TeamColor;
  text: string;
  /** A new picture; without one an image avatar keeps the stored version. */
  chosen: ChosenPicture | null;
  /** The role's stored picture, when it has one. */
  storedVersion: string | null;
  name: string;
  duty: string;
  /** Empty: each member's own. */
  model: string;
  effort: string;
  /** The role's own switching rules; a rule left out follows the team's. */
  rules: TeamRoleRules;
  /** The kinds of work it covers, its main kind first. */
  kinds: WorkKind[];
  /** The template the words came from, while they are unchanged. */
  template: string | null;
}

export type DraftProblem =
  | 'nameRequired'
  | 'nameTooLong'
  | 'dutyTooLong'
  | 'textRequired'
  | 'textTooLong'
  | 'pictureRequired';

export const NEW_ROLE: RoleDraft = {
  kind: 'icon',
  icon: 'security',
  color: 'blue',
  text: '',
  chosen: null,
  storedVersion: null,
  name: '',
  duty: '',
  model: '',
  effort: '',
  rules: {},
  kinds: [],
  template: null,
};

export function draftOf(role: TeamRole, t: TFunction): RoleDraft {
  const { avatar } = role;
  return {
    kind: avatar.kind,
    icon: avatar.kind === 'icon' ? avatar.icon : NEW_ROLE.icon,
    color: avatar.kind === 'image' ? NEW_ROLE.color : avatar.color,
    text: avatar.kind === 'text' ? avatar.text : '',
    chosen: null,
    storedVersion: avatar.kind === 'image' ? avatar.version : null,
    name: roleName(role, t),
    duty: dutyOf(role, t),
    model: role.model ?? '',
    effort: role.effort ?? '',
    rules: role.rules,
    kinds: kindsOf(role),
    template: null,
  };
}

/** What keeps the draft from being kept, field by field; empty when it can be. */
export function draftProblems(draft: RoleDraft): Partial<Record<string, DraftProblem>> {
  const name = draft.name.trim();
  const text = draft.text.trim();
  return {
    ...(name === ''
      ? { name: 'nameRequired' as const }
      : charLength(name) > MAX_ROLE_NAME_CHARS
        ? { name: 'nameTooLong' as const }
        : {}),
    ...(byteLength(draft.duty) > MAX_ROLE_DUTY_BYTES ? { duty: 'dutyTooLong' as const } : {}),
    ...(draft.kind === 'text' && text === '' ? { text: 'textRequired' as const } : {}),
    ...(draft.kind === 'text' && charLength(text) > MAX_ROLE_MONOGRAM_CHARS
      ? { text: 'textTooLong' as const }
      : {}),
    ...(draft.kind === 'image' && !draft.chosen && !draft.storedVersion
      ? { image: 'pictureRequired' as const }
      : {}),
  };
}

/**
 * The avatar to send with the role's words. A new picture goes separately, once the role exists
 * (`teams.setRoleImage`); until then the role keeps what it had, or the icon picked.
 */
export function avatarOf(draft: RoleDraft, current?: TeamRoleAvatar): TeamRoleAvatar {
  if (draft.kind === 'text') return { kind: 'text', text: draft.text.trim(), color: draft.color };
  if (draft.kind === 'image') {
    if (draft.storedVersion && !draft.chosen)
      return { kind: 'image', version: draft.storedVersion };
    if (current) return current;
  }
  return { kind: 'icon', icon: draft.icon, color: draft.color };
}

/** A preset's own words stay its own, so they follow the interface's language. */
function ownWords(value: string, preset: string | null): string | undefined {
  const trimmed = value.trim();
  return preset !== null && trimmed === preset.trim() ? undefined : trimmed;
}

export function newRoleCall(team: string, draft: RoleDraft): NewTeamRole {
  return {
    team,
    name: draft.name.trim(),
    duty: draft.duty.trim(),
    avatar: avatarOf(draft),
    model: draft.model || undefined,
    effort: draft.effort || undefined,
    rules: draft.rules,
    ...(draft.kinds.length > 0 ? { kinds: [...draft.kinds] } : {}),
  };
}

export function updateRoleCall(
  team: string,
  role: TeamRole,
  draft: RoleDraft,
  t: TFunction,
): UpdateTeamRole {
  const preset = role.preset;
  return {
    team,
    role: role.id,
    name: ownWords(draft.name, preset ? t(`teamsPresets.${preset}.name`) : null),
    duty: ownWords(draft.duty, preset ? t(`teamsPresets.${preset}.duty`) : null),
    avatar: avatarOf(draft, role.avatar),
    model: draft.model || undefined,
    effort: draft.effort || undefined,
    rules: draft.rules,
  };
}

/** What the preview shows: the avatar as it will be, before anything is kept. */
export function previewAvatar(draft: RoleDraft): TeamRoleAvatar {
  if (draft.kind === 'text') {
    return { kind: 'text', text: draft.text.trim() || '?', color: draft.color };
  }
  if (draft.kind === 'image') {
    return draft.storedVersion && !draft.chosen
      ? { kind: 'image', version: draft.storedVersion }
      : { kind: 'image', version: '' };
  }
  return { kind: 'icon', icon: draft.icon, color: draft.color };
}
