import { Clock3, FolderSearch, RefreshCw, Settings } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import type { FolderView } from '@/ipc/types';
import { baseName } from '@/lib/paths';
import { isWindows } from '@/lib/platform';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { InlineError } from '@/ui/InlineError';
import { type FolderProblemInfo, folderProblem } from './problems';

export interface FolderProblemProps {
  folder: FolderView;
  isRechecking: boolean;
  onRecheck: () => void;
  onStopSharing: () => void;
  className?: string;
}

/**
 * What is wrong with a shared folder, with the buttons that fix it. While the daemon keeps
 * finding a folder unreachable that may come back by itself, it says since when, calmly; the
 * notice goes away by itself once the folder opens again.
 */
export function FolderProblem({
  folder,
  isRechecking,
  onRecheck,
  onStopSharing,
  className,
}: FolderProblemProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const host = useHost();
  const windows = isWindows();
  const problem = folderProblem(folder, windows);
  if (!problem) return null;

  const name = baseName(folder.path);
  const disk = problem.disk ?? name;
  const recheck = (
    <Button size="small" icon={<RefreshCw />} isPending={isRechecking} onPress={onRecheck}>
      {t('folders.recheck')}
    </Button>
  );
  const stop = (
    <Button size="small" onPress={onStopSharing}>
      {t('folders.stopSharing')}
    </Button>
  );
  const reveal = (variant?: 'primary') => (
    <Button
      size="small"
      variant={variant}
      icon={<FolderSearch />}
      onPress={() => void host.revealInFinder(folder.path)}
    >
      {t(windows ? 'folders.windows.showInFinder' : 'folders.showInFinder')}
    </Button>
  );
  const settings = (
    <Button
      size="small"
      icon={<Settings />}
      onPress={() => void host.openSystemSettings('filesAndFolders')}
    >
      {t('folders.openSettings')}
    </Button>
  );

  const actions: Record<FolderProblemInfo['kind'], ReactNode> = {
    missing: (
      <>
        {recheck}
        {stop}
      </>
    ),
    diskMissing: (
      <>
        {recheck}
        {stop}
      </>
    ),
    changed: (
      <>
        <Button size="small" variant="primary" isPending={isRechecking} onPress={onRecheck}>
          {t('folders.reshare')}
        </Button>
        {stop}
      </>
    ),
    refused: (
      <>
        {recheck}
        {settings}
      </>
    ),
    noPermission: (
      <>
        {reveal('primary')}
        {recheck}
      </>
    ),
    // Windows keeps folder permissions in the folder's own properties.
    inaccessible: windows ? (
      <>
        {reveal('primary')}
        {recheck}
      </>
    ) : (
      <>
        {recheck}
        {reveal()}
      </>
    ),
  };
  const details = problem.osError && {
    code: problem.osError.code,
    message: problem.osError.message,
  };

  const names = { name, disk };
  if (problem.since) {
    return (
      <InlineError
        className={className}
        tone="warn"
        icon={<Clock3 />}
        title={t('folders.problem.unreachableSince', { time: format.clock(problem.since) })}
        hint={t(windows ? WINDOWS_TEXTS.hint : WAITING_HINTS[problem.kind], names)}
        details={details}
        actions={actions[problem.kind]}
      />
    );
  }
  const text = windows && problem.kind === 'inaccessible' ? WINDOWS_TEXTS : TEXTS[problem.kind];
  return (
    <InlineError
      className={className}
      tone={problem.kind === 'changed' ? 'warn' : 'danger'}
      title={t(text.title, names)}
      hint={t(text.hint, names)}
      details={details}
      actions={actions[problem.kind]}
    />
  );
}

const TEXTS = {
  missing: { title: 'folders.problem.missing', hint: 'folders.problem.missingHint' },
  diskMissing: { title: 'folders.problem.diskMissing', hint: 'folders.problem.diskMissingHint' },
  changed: { title: 'folders.problem.changed', hint: 'folders.problem.changedHint' },
  refused: { title: 'folders.problem.refused', hint: 'folders.problem.refusedHint' },
  noPermission: {
    title: 'folders.problem.noPermission',
    hint: 'folders.problem.noPermissionHint',
  },
  inaccessible: {
    title: 'folders.problem.inaccessible',
    hint: 'folders.problem.inaccessibleHint',
  },
} as const;

const WINDOWS_TEXTS = {
  title: 'folders.problem.windows.inaccessible',
  hint: 'folders.problem.windows.inaccessibleHint',
} as const;

/** Only the problems that can come back by themselves are waited out; see `problems.ts`. */
const WAITING_HINTS = {
  missing: 'folders.problem.missingHint',
  diskMissing: 'folders.problem.unreachable.diskMissing',
  changed: 'folders.problem.changedHint',
  refused: 'folders.problem.unreachable.refused',
  noPermission: 'folders.problem.unreachable.noPermission',
  inaccessible: 'folders.problem.unreachable.inaccessible',
} as const;
