// Files on this computer that a task names: text opens in the editor, as an account that
// shares the folder sees it, and anything else is shown where it is.
import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { guestFolder } from '@/features/claudeChat/fileLinks';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { baseName, isWithin, tildePath } from '@/lib/paths';
import { showToast } from '@/ui/Toast';

/** What no text editor should be handed. */
const NOT_TEXT =
  /\.(png|jpe?g|gif|webp|heic|bmp|tiff?|ico|pdf|zip|gz|tgz|bz2|xz|7z|rar|tar|dmg|iso|app|exe|dll|so|dylib|bin|o|a|class|jar|wasm|mp[34]|mov|avi|mkv|wav|flac|ttf|otf|woff2?|docx?|xlsx?|pptx?|key|numbers|pages)$/i;

export function isTextPath(path: string): boolean {
  return !NOT_TEXT.test(path);
}

/** A path as read: within a project folder from that folder, else from home. */
export function shownPath(path: string, folders: readonly string[]): string {
  const folder = folders.find((each) => path !== each && isWithin(path, each));
  return folder ? path.slice(folder.length).replace(/^[\\/]+/, '') : tildePath(path);
}

/** The account whose shared folders decide whether the editor can open a task's files. */
function editorAccount(task: CrewTask, project: CrewProject): string | null {
  if (task.chat) return task.chat.instance;
  if ('account' in task.worker) return task.worker.account;
  const lead = project.members.find((member) => member.isLead === true);
  return lead && 'account' in lead.worker ? lead.worker.account : null;
}

export function useOpenFile(task: CrewTask, project: CrewProject) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const account = editorAccount(task, project);
  const notFound = useCallback(
    (path: string) =>
      showToast({
        title: t('crewTask.report.notFound', { name: baseName(path) }),
        tone: 'warn',
      }),
    [t],
  );
  const reveal = useCallback(
    (path: string) => {
      void host.revealInFinder(path).catch((error: unknown) => {
        if (toApiError(error).code === 'not_found') notFound(path);
        else showError(error);
      });
    },
    [host, notFound, showError],
  );
  const open = useCallback(
    (path: string, line?: number) => {
      const linuxPath = guestFolder(path);
      if (account === null || linuxPath === null || !isTextPath(path)) {
        reveal(path);
        return;
      }
      void host.openInEditor(account, linuxPath, line).catch((error: unknown) => {
        const { code } = toApiError(error);
        if (code === 'folder_not_shared') reveal(path);
        else if (code === 'not_found') notFound(path);
        else showError(error);
      });
    },
    [account, host, notFound, reveal, showError],
  );
  return { open, reveal };
}
