import catalogEn from '@errors/errors.en.json';
import catalogJa from '@errors/errors.ja.json';
import windowsEn from '@errors/errors.windows.en.json';
import windowsJa from '@errors/errors.windows.ja.json';
import windowsZhCN from '@errors/errors.windows.zh-CN.json';
import windowsZhTW from '@errors/errors.windows.zh-TW.json';
import catalogZhCN from '@errors/errors.zh-CN.json';
import catalogZhTW from '@errors/errors.zh-TW.json';
import type { ApiError, ErrorCode, Language } from '@/ipc/types';
import { formatBytes, formatList } from '@/lib/format';
import { tildePath } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { i18n, languageTag } from './index';

export interface ErrorText {
  /** What happened. */
  title: string;
  /** How to fix it. */
  hint: string;
}

type Catalog = Record<string, ErrorText | undefined>;

const catalogs: Record<Language, Catalog> = {
  en: catalogEn,
  'zh-TW': catalogZhTW,
  'zh-CN': catalogZhCN,
  ja: catalogJa,
};

// The shared catalogs are worded for the Mac; on Windows these replace the entries that say so.
const windowsCatalogs: Record<Language, Catalog> = {
  en: windowsEn,
  'zh-TW': windowsZhTW,
  'zh-CN': windowsZhCN,
  ja: windowsJa,
};

function catalogEntry(code: string, language: Language): ErrorText | undefined {
  return (isWindows() ? windowsCatalogs[language][code] : undefined) ?? catalogs[language][code];
}

/**
 * Same rule as `fill_placeholders` in cm-proto, so the app and the command line tool show
 * identical text: `{name}` is replaced when a value exists and kept otherwise.
 */
export function fillPlaceholders(template: string, params: Record<string, string> = {}): string {
  return template.replace(/\{([^{}]*)\}/g, (match, name: string) => params[name] ?? match);
}

export function placeholderNames(template: string): string[] {
  return [...template.matchAll(/\{([^{}]*)\}/g)].map((match) => match[1] ?? '');
}

export function hasCatalogEntry(code: ErrorCode, language: Language): boolean {
  return catalogs[language][code] !== undefined;
}

// The daemon fills these with absolute paths, or with lists joined by ", ".
const PATH_PARAMS = new Set(['path', 'folder', 'dir', 'file']);
const LIST_PARAMS = new Set(['accounts', 'folders']);

/** Parameters as people read them: the home folder as `~`, lists joined the language's way. */
export function displayParams(
  params: Record<string, string> = {},
  language: Language,
): Record<string, string> {
  return Object.fromEntries(
    Object.entries(params).map(([key, value]) => {
      if (PATH_PARAMS.has(key)) return [key, tildePath(value)];
      if (LIST_PARAMS.has(key)) {
        return [key, formatList(value.split(', ').map(tildePath), languageTag(language))];
      }
      return [key, value];
    }),
  );
}

/** The UI texts that say why Windows can't run Linux, by the daemon's `reason`. */
const VIRTUALIZATION_REASONS = {
  feature_off: 'featureOff',
  restart_pending: 'restartPending',
  not_running: 'notRunning',
  runtime_verification_failed: 'runtimeVerificationFailed',
  runtime_failed: 'runtimeFailed',
} as const;

/**
 * The UI texts that say what company policy blocked about the local account Linux runs as for
 * a domain or Microsoft Entra ID user, and what IT has to allow, by the daemon's `reason`.
 */
const HELPER_REASONS = {
  windows_helper_account: 'account',
  windows_helper_logon: 'logon',
  windows_helper_conflict: 'conflict',
} as const;

const IN_USE_ITEMS = [
  'linux_disk',
  'account_files',
  'browser_profile',
  'archive_file',
  'workspace',
] as const;

/** Where an account copy is saved or prepared, explained with the sizes the daemon measured. */
function archiveText(error: ApiError, language: Language): ErrorText | null {
  const params = error.params ?? {};
  const raw = params.reason ?? '';
  const t = i18n.getFixedT(language);
  const path = tildePath(params.path ?? '');
  const bytes = (value: string | undefined) => {
    const number = Number(value);
    return value && Number.isFinite(number) ? formatBytes(number, languageTag(language)) : null;
  };
  if (error.code === 'folder_access_denied' && raw === 'archive_destination') {
    return {
      title: t('accountTransfer.errors.destinationDeniedTitle', { path }),
      hint: t(
        isWindows()
          ? 'accountTransfer.errors.windows.destinationDeniedHint'
          : 'accountTransfer.errors.destinationDeniedHint',
      ),
    };
  }
  if (error.code === 'folder_missing' && raw === 'archive_destination') {
    return {
      title: t('accountTransfer.errors.destinationMissingTitle', { path }),
      hint: t('accountTransfer.errors.destinationMissingHint'),
    };
  }
  if (error.code === 'not_enough_disk' && raw === 'archive_destination') {
    const needed = bytes(params.needed);
    const available = bytes(params.available);
    return {
      title: t('accountTransfer.errors.destinationSpaceTitle'),
      hint:
        needed && available
          ? t('accountTransfer.errors.destinationSpaceHint', { needed, available })
          : t('accountTransfer.errors.destinationSpaceHintPlain'),
    };
  }
  if (error.code === 'not_enough_disk' && raw === 'archive_workspace') {
    const available = bytes(params.available);
    return {
      title: t('accountTransfer.errors.workspaceSpaceTitle'),
      hint: available
        ? t('accountTransfer.errors.workspaceSpaceHint', { available })
        : t('accountTransfer.errors.workspaceSpaceHintPlain'),
    };
  }
  const item = IN_USE_ITEMS.find((known) => known === params.item);
  if (error.code === 'file_in_use' && item) {
    return {
      title: t(`accountTransfer.errors.inUse.${item}`),
      hint: catalogEntry('file_in_use', language)?.hint ?? '',
    };
  }
  return null;
}

/**
 * Why a shared folder could not be opened, as the Mac says it: macOS refusing the background
 * service, the folder's own permissions, or its disk not connected. The catalog's text covers
 * every cause at once, and Windows has its own.
 */
function folderText(error: ApiError, language: Language): ErrorText | null {
  if (isWindows()) return null;
  const raw = error.params?.reason ?? '';
  const isDenial = error.code === 'folder_access_denied' && Object.hasOwn(FOLDER_DENIALS, raw);
  const cause = isDenial
    ? FOLDER_DENIALS[raw as keyof typeof FOLDER_DENIALS]
    : error.code === 'folder_missing' && raw === 'disk_missing'
      ? 'diskMissing'
      : null;
  if (!cause) return null;
  const t = i18n.getFixedT(language);
  const path = tildePath(error.params?.path ?? '');
  return {
    title: t(`folders.errors.${cause}.title`, { path }),
    hint: t(`folders.errors.${cause}.hint`),
  };
}

const FOLDER_DENIALS = { refused: 'refused', no_permission: 'noPermission' } as const;

/** The role-based teams' refusals the person can act on, by the daemon's `reason`. */
const TEAM_REASONS = {
  handed_out_in_team: 'handedOutInTeam',
  no_folder: 'noFolder',
  not_a_team_folder: 'notTeamFolder',
  lead_role: 'leadRole',
  agent_lead: 'agentLead',
  duplicate_member: 'duplicateMember',
  too_many_members: 'tooManyMembers',
  role_in_use: 'roleInUse',
  too_many_teams: 'tooManyTeams',
  too_many_roles: 'tooManyRoles',
  custom_role_needs_text: 'customRoleNeedsText',
  // Handing a task to someone else (`team.reassign`).
  task_running: 'taskRunning',
  task_not_movable: 'taskNotMovable',
  eligibility_and_to: 'eligibilityAndTo',
  not_a_team_task: 'notATeamTask',
  not_in_role: 'notInRole',
  team_deleted: 'teamDeleted',
  role_removed: 'roleRemoved',
  member_held: 'memberHeld',
  member_signed_out: 'memberSignedOut',
  member_limited: 'memberLimited',
  assignment_full: 'assignmentFull',
  member_full: 'memberFull',
} as const;

/** Automatic dispatch's refusals (docs/team-dispatch.md), worded with its own texts. */
const DISPATCH_REASONS = {
  engine_mismatch: 'engineMismatch',
  decided: 'decided',
  member_gone: 'memberGone',
} as const;

function dispatchText(error: ApiError, language: Language): ErrorText | null {
  const raw = error.params?.reason ?? '';
  if (!Object.hasOwn(DISPATCH_REASONS, raw)) return null;
  const t = i18n.getFixedT(language);
  const key = DISPATCH_REASONS[raw as keyof typeof DISPATCH_REASONS];
  // The member a card would have added, by the name the card gave it, when it gave one.
  const name = error.params?.reference?.trim();
  if (key === 'memberGone' && name) {
    return {
      title: t('teamsDispatch.refused.memberGoneNamed', { name }),
      hint: t('teamsDispatch.refused.memberGone.hint'),
    };
  }
  return {
    title: t(`teamsDispatch.refused.${key}.title` as const),
    hint: t(`teamsDispatch.refused.${key}.hint` as const),
  };
}

/** Known reasons refine a general protocol code without displaying raw daemon text. */
function reasonText(error: ApiError, language: Language): ErrorText | null {
  const raw = error.params?.reason ?? '';
  const t = i18n.getFixedT(language);
  const dispatch = dispatchText(error, language);
  if (dispatch) return dispatch;
  const archive = archiveText(error, language);
  if (archive) return archive;
  const folder = folderText(error, language);
  if (folder) return folder;
  if (Object.hasOwn(TEAM_REASONS, raw)) {
    const team = TEAM_REASONS[raw as keyof typeof TEAM_REASONS];
    return {
      title: t(`errorReason.team.${team}.title` as const),
      hint: t(`errorReason.team.${team}.hint` as const),
    };
  }
  if (error.code === 'account_archive_unsupported' && raw === 'browser_copy_unsupported') {
    return {
      title: t('accountTransfer.copyUnsupportedTitle'),
      hint: t('accountTransfer.copyUnsupportedHint'),
    };
  }
  // Not a layout or version mismatch, which is what the catalog's text is about.
  if (error.code === 'account_archive_unsupported' && raw === 'linux_disk_damaged') {
    return {
      title: t('accountTransfer.diskDamagedTitle'),
      hint: t('accountTransfer.diskDamagedHint'),
    };
  }
  // The catalog's own title is about proxy passwords; its hint fits the phone pairings too.
  if (error.code === 'keychain_failed' && raw === 'phone_pairings') {
    return {
      title: t('errorReason.phonePairings.title'),
      hint: catalogEntry('keychain_failed', language)?.hint ?? '',
    };
  }
  if (error.code === 'keychain_denied' && raw === 'browser_copy_key') {
    return {
      title: t('accountTransfer.copyKeyTitle'),
      hint: t(isWindows() ? 'accountTransfer.windows.copyKeyHint' : 'accountTransfer.copyKeyHint'),
    };
  }
  if (error.code === 'backup_corrupt' && raw === 'browser_copy_invalid') {
    return {
      title: t('accountTransfer.copyInvalidTitle'),
      hint: t('accountTransfer.copyInvalidHint'),
    };
  }
  if (error.code === 'invalid_request' && raw === 'terminal_image_limit') {
    return {
      title: t('errorReason.terminalImage.limit.title'),
      hint: t('errorReason.terminalImage.limit.hint'),
    };
  }
  if (error.code === 'invalid_request' && (raw === 'locked' || raw === 'page_locked')) {
    return {
      title: t('sharePages.errors.lockedTitle'),
      hint: t('sharePages.errors.lockedHint'),
    };
  }
  if (error.code === 'update_failed' && raw === 'elevation_declined') {
    return {
      title: t('errorReason.updateDeclined.title'),
      hint: t('errorReason.updateDeclined.hint'),
    };
  }
  // Only the Mac's 桌面版 helper app sends it: one from before an update went away unclosed.
  if (error.code === 'disconnected' && raw === 'desktop_helper_left') {
    return {
      title: t('errorReason.desktopHelperLeft.title'),
      hint: t('errorReason.desktopHelperLeft.hint'),
    };
  }
  if (error.code === 'cancelled' && raw === 'terminal_image_ended') {
    return {
      title: t('errorReason.terminalImage.ended.title'),
      hint: t('errorReason.terminalImage.ended.hint'),
    };
  }
  if (error.code === 'vm_start_failed' && isWindows() && Object.hasOwn(HELPER_REASONS, raw)) {
    const helper = HELPER_REASONS[raw as keyof typeof HELPER_REASONS];
    return {
      title: t(`errorReason.windowsHelper.${helper}.title` as const),
      hint: t(`errorReason.windowsHelper.${helper}.hint` as const),
    };
  }
  if (error.code !== 'virtualization_unavailable' || !isWindows()) return null;
  if (!Object.hasOwn(VIRTUALIZATION_REASONS, raw)) return null;
  const reason = VIRTUALIZATION_REASONS[raw as keyof typeof VIRTUALIZATION_REASONS];
  return {
    title: t(`errorReason.virtualizationUnavailable.${reason}.title` as const),
    hint: t(`errorReason.virtualizationUnavailable.${reason}.hint` as const),
  };
}

export function describeError(error: ApiError, language: Language): ErrorText {
  const special = reasonText(error, language);
  if (special) return special;
  const text = catalogEntry(error.code, language);
  if (!text) return { title: error.message, hint: '' };
  const params = displayParams(error.params, language);
  if (params.component !== BASE_IMAGE) {
    return {
      title: fillPlaceholders(text.title, params),
      hint: fillPlaceholders(text.hint, params),
    };
  }
  const named = { ...params, component: BASE_IMAGE_NAMES[language] };
  return {
    title: fillPlaceholders(hugComponent(text.title), named),
    hint: fillPlaceholders(hugComponent(text.hint), named),
  };
}

/**
 * Same rule as `base_image` in cm-proto: the daemon names the base image "Linux" in
 * `{component}` for every language and for apps from before it was the sandbox base image.
 */
const BASE_IMAGE = 'Linux';
const BASE_IMAGE_NAMES: Record<Language, string> = {
  en: 'the sandbox base image',
  'zh-TW': '沙箱基底映像',
  'zh-CN': '沙箱基础镜像',
  ja: 'サンドボックスのベースイメージ',
};

/** Drops the space a template keeps between `{component}` and CJK text for Latin names. */
function hugComponent(template: string): string {
  return template
    .replace(/(?<=[^\p{ASCII}]) \{component\}/u, '{component}')
    .replace(/\{component\} (?=[^\p{ASCII}])/u, '{component}');
}
