import type { TFunction } from 'i18next';
import { tildePath } from './paths';
import { isWindows } from './platform';

/** What the daemon reports as `rcFile` once the commands' folder is in the Windows user PATH. */
export const WINDOWS_USER_PATH = 'HKEY_CURRENT_USER\\Environment\\Path';

export interface PathTarget {
  /** Whether "Add to PATH" changes the Windows user PATH variable instead of a shell startup file. */
  userVariable: boolean;
  /** How sentences name it: a startup file such as `~/.zshrc`, or the user PATH variable. */
  name: string;
}

/** Where "Add to PATH" makes its change, given the daemon's `rcFile`. */
export function pathTarget(rcFile: string | null, t: TFunction): PathTarget {
  if (rcFile === WINDOWS_USER_PATH || (rcFile === null && isWindows())) {
    return { userVariable: true, name: t('settings.commands.userPathVariable') };
  }
  return { userVariable: false, name: tildePath(rcFile ?? '~/.zshrc') };
}
