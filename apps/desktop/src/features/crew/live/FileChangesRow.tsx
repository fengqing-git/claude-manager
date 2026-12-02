import { FilePenLine, FilePlus2, FileX2 } from 'lucide-react';
import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { ToolChild } from '@/features/claudeChat/chatModel';
import { DotsSpinner } from '@/features/claudeChat/kit/DotsSpinner';
import { ICON_SM, ICON_XS } from '@/features/claudeChat/kit/icons';
import { CallMeta } from '@/features/claudeChat/tools/CallMeta';
import { RowHead } from '@/features/claudeChat/tools/RowHead';
import styles from './LiveRows.module.css';
import type { FileChange, FileChangeKind } from './liveModel';

const ICONS = { add: FilePlus2, delete: FileX2, update: FilePenLine } as const;

function nameOf(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/**
 * Files a helper changed without saying how (Codex): one line like an edit's, opening to the
 * files, each marked added, changed or deleted.
 */
export function FileChangesRow({
  id,
  call,
  files,
}: {
  id: string;
  call: ToolChild;
  files: readonly FileChange[];
}) {
  const { t } = useTranslation();
  const [isOpen, setIsOpen] = useState(false);
  const head = useId();
  const panel = useId();
  const isRunning = call.state === 'running';
  const [only] = files;
  const kind: FileChangeKind = files.length === 1 && only ? only.kind : 'update';
  const Icon = ICONS[kind];
  const title =
    files.length === 1 && only
      ? t(`crewLive.files.${isRunning ? 'live' : 'done'}.${only.kind}`, { name: nameOf(only.path) })
      : t(isRunning ? 'crewLive.files.liveMany' : 'crewLive.files.doneMany', {
          count: files.length,
        });
  return (
    <div className={styles.callRow} data-item-id={id}>
      <RowHead
        id={head}
        icon={
          isRunning ? <DotsSpinner isSmall label={t('chat.toolRunning')} /> : <Icon {...ICON_SM} />
        }
        title={title}
        meta={<CallMeta item={call} stats={null} isReasonShown />}
        isOpen={isOpen}
        controls={panel}
        onToggle={() => setIsOpen((open) => !open)}
      />
      {isOpen && (
        <div id={panel} className={styles.panel}>
          {call.state === 'error' && call.output && (
            <p className={styles.error} role="alert">
              {call.output}
            </p>
          )}
          <ul className={styles.files} aria-labelledby={head}>
            {files.map((file) => {
              const FileIcon = ICONS[file.kind];
              return (
                <li key={`${file.kind}:${file.path}`} className={styles.file}>
                  <FileIcon {...ICON_XS} />
                  <span className={styles.filePath} title={file.path}>
                    {file.path}
                  </span>
                  <span className={styles.fileKind} data-kind={file.kind}>
                    {t(`crewLive.files.kind.${file.kind}`)}
                  </span>
                </li>
              );
            })}
          </ul>
        </div>
      )}
    </div>
  );
}
