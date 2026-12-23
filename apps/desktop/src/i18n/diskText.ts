import type { TFunction } from 'i18next';
import type { ApiError, DiskMissingCause, Language } from '@/ipc/types';
import { diskOf } from '@/lib/diskPlaces';
import { formatBytes } from '@/lib/format';
import { tildePath } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import type { ErrorText } from './errorText';
import { i18n, languageTag } from './index';

/** The disk a path is on in a word: `D:`, `T7`, or 「這台 Mac」 for the Mac's own. */
export function diskName(path: string, t: TFunction): string {
  return diskOf(path) ?? t('disks.thisMac');
}

/** Why a sandbox can't be reached and what brings it back. */
export function describeDiskMissing(
  cause: DiskMissingCause,
  path: string,
  t: TFunction,
): ErrorText {
  const names = { path: tildePath(path), drive: diskName(path, t) };
  if (cause === 'notConnected' && isWindows()) {
    return {
      title: t('disks.missing.notConnected.windows.title', names),
      hint: t('disks.missing.notConnected.windows.hint', names),
    };
  }
  return {
    title: t(`disks.missing.${cause}.title`, names),
    hint: t(`disks.missing.${cause}.hint`, names),
  };
}

const MISSING_CAUSES: Readonly<Record<string, DiskMissingCause>> = {
  not_connected: 'notConnected',
  folder_missing: 'folderMissing',
  refused: 'refused',
  no_permission: 'noPermission',
  unreadable: 'unreadable',
};

/** Why sandboxes can't go in a folder, by the daemon's `reason`; those that need more are below. */
const REFUSALS = {
  network: 'network',
  own_folder: 'ownFolder',
  taken: 'taken',
  unsafe_parent: 'unsafeParent',
  unsafe_drive: 'unsafeDrive',
  drive_alias: 'driveAlias',
  unsupported_drive: 'unsupportedDrive',
  drives_hidden: 'drivesHidden',
  removable: 'removable',
  not_writable: 'notWritable',
  read_only: 'readOnly',
  cloud: 'cloud',
  efs_encrypted: 'efsEncrypted',
  link: 'link',
  unsupported_characters: 'unsupportedCharacters',
  missing: 'missing',
  disk_missing: 'diskMissing',
  locked: 'locked',
  not_a_folder: 'notAFolder',
  path_too_long: 'pathTooLong',
  not_local_path: 'notLocalPath',
  unusable_name: 'unusableName',
  refused: 'refused',
  no_permission: 'noPermission',
} as const;

const MOVE_FAILURES = {
  mismatch: 'mismatch',
  target_lost: 'targetLost',
  target_full: 'targetFull',
  copy: 'copy',
} as const;

/** Windows: why a sandbox that is all there can't start from where it is. */
const START_FAILURES = {
  windows_disk_location_refused: 'locationRefused',
  windows_drives_hidden: 'drivesHidden',
  windows_runtime_service_outdated: 'serviceOutdated',
  windows_disk_path_characters: 'diskCharacters',
  windows_install_path_characters: 'installCharacters',
} as const;

function sizeOf(value: string | undefined, language: Language): string | null {
  const bytes = Number(value);
  return value && Number.isFinite(bytes) ? formatBytes(bytes, languageTag(language)) : null;
}

/** One sentence on why the folder `error` is about can't hold sandboxes; null when unknown. */
function refusal(error: ApiError, language: Language): string | null {
  const params = error.params ?? {};
  const reason = params.reason ?? '';
  const t = i18n.getFixedT(language);
  const path = params.path ?? '';
  switch (reason) {
    case 'not_enough_space': {
      const need = sizeOf(params.needed, language);
      const free = sizeOf(params.available, language);
      return need && free ? t('disks.refusal.notEnoughSpace', { need, free }) : null;
    }
    case 'file_system': {
      const needed = isWindows() ? 'NTFS' : 'APFS';
      return params.file_system
        ? t('disks.refusal.fileSystem', { fs: params.file_system, needed })
        : t('disks.refusal.fileSystemUnknown', { needed });
    }
    case 'shared':
      return params.account
        ? t('disks.refusal.shared', { name: params.account })
        : t('disks.refusal.sharedUnnamed');
    case 'not_here':
      return params.account
        ? t('disks.refusal.notHere', { name: params.account })
        : t('disks.refusal.notHereUnnamed');
    case 'unreadable':
      return params.code
        ? t('disks.refusal.unreadable', { code: params.code })
        : t('disks.refusal.unreadablePlain');
    default: {
      if (!Object.hasOwn(REFUSALS, reason)) return null;
      const known = REFUSALS[reason as keyof typeof REFUSALS];
      return t(`disks.refusal.${known}`, { path: tildePath(path), drive: diskName(path, t) });
    }
  }
}

/**
 * What went wrong about where a sandbox is, or is to go, by the reason the daemon gives. The
 * catalog's own text covers every reason at once.
 */
export function diskErrorText(
  error: ApiError,
  language: Language,
  general: ErrorText | undefined,
): ErrorText | null {
  const { reason = '', path = '', account } = error.params ?? {};
  const t = i18n.getFixedT(language);
  switch (error.code) {
    case 'disk_missing': {
      const cause = MISSING_CAUSES[reason];
      return cause && path ? describeDiskMissing(cause, path, t) : null;
    }
    case 'disk_location_unusable': {
      const hint = refusal(error, language);
      const title = general?.title.replace('{path}', () => tildePath(path));
      return hint && title ? { title, hint } : null;
    }
    case 'disk_move_failed': {
      if (!account || !Object.hasOwn(MOVE_FAILURES, reason)) return null;
      const known = MOVE_FAILURES[reason as keyof typeof MOVE_FAILURES];
      return {
        title: t('disks.move.failed.title', { name: account }),
        hint: t(`disks.move.failed.${known}`, { drive: diskName(path, t) }),
      };
    }
    case 'vm_start_failed': {
      if (!isWindows() || !Object.hasOwn(START_FAILURES, reason)) return null;
      const known = START_FAILURES[reason as keyof typeof START_FAILURES];
      return { title: t(`disks.start.${known}.title`), hint: t(`disks.start.${known}.hint`) };
    }
    default:
      return null;
  }
}
