// A conversation's folder that is shared with its account and cannot be used now, as with the disk
// it is on away. Until it is back, the background service lists the conversation as only in Linux,
// as it does one that is in no shared folder.
import { useTranslation } from 'react-i18next';
import { hostPath } from '@/features/claudeChat/fileLinks';
import { folderProblem } from '@/features/folders/problems';
import { useFolders } from '@/ipc/queries';
import type { InstanceId } from '@/ipc/types';
import { baseName, isWithin } from '@/lib/paths';
import { isWindows } from '@/lib/platform';

/** What is wrong with a shared folder, in the words of its own page. */
export interface AwayFolder {
  /** Where the conversation started, as this computer names it. */
  path: string;
  /** In a word or two. */
  state: string;
  title: string;
  /** What brings it back. */
  hint: string;
}

/** Tells why `account` cannot use the shared folder that `path` is in; null for a path in none. */
export function useAwayFolder(account: InstanceId): (path: string) => AwayFolder | null {
  const { t } = useTranslation();
  const { data: folders } = useFolders();
  return (listed) => {
    const windows = isWindows();
    const [folder] = (folders ?? [])
      .filter(
        ({ instances, path }) =>
          instances.includes(account) && isWithin(hostPath(listed, path), path),
      )
      .sort((a, b) => b.path.length - a.path.length);
    const problem = folder && folderProblem(folder, windows);
    if (!problem) return null;
    const { kind } = problem;
    const name = baseName(folder.path);
    const names = { name, disk: problem.disk ?? name };
    const path = hostPath(listed, folder.path);
    if (windows && kind === 'inaccessible') {
      return {
        path,
        state: t('folders.states.windows.inaccessible'),
        title: t('folders.problem.windows.inaccessible'),
        hint: t('folders.problem.windows.inaccessibleHint', names),
      };
    }
    return {
      path,
      state: t(`folders.states.${kind}`),
      title: t(`folders.problem.${kind}`, names),
      hint: t(`folders.problem.${kind}Hint`, names),
    };
  };
}
