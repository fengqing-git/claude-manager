import { CircleAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ICON_SM } from '@/features/claudeChat/kit/icons';
import { SystemRow } from '@/features/claudeChat/transcript/SystemRows';
import type { InstanceView } from '@/ipc/types';
import type { Collaborator } from '../collaborator';
import { FileChangesRow } from './FileChangesRow';
import styles from './LiveRows.module.css';
import type { LiveOwn, LiveRow } from './liveModel';
import { MessageRow } from './MessageRow';
import { OutputLog } from './OutputLog';
import { SubagentRow } from './SubagentRow';

function RunLine({ id, run }: { id: string; run: Extract<LiveOwn, { kind: 'run' }> }) {
  const { t } = useTranslation();
  const words =
    run.run <= 1 ? t('teamLive.run.first') : t('teamLive.run.again', { number: run.run });
  return (
    <div className={styles.run} data-item-id={id}>
      <span className={styles.runText}>
        {words}
        {run.model && <span className={styles.runModel}>{run.model}</span>}
      </span>
    </div>
  );
}

function Alert({ id, title, detail }: { id: string; title: string; detail?: string }) {
  return (
    <div className={styles.alert} data-item-id={id} role="note">
      <CircleAlert {...ICON_SM} />
      <span className={styles.alertText}>
        <span>{title}</span>
        {detail && <span className={styles.alertDetail}>{detail}</span>}
      </span>
    </div>
  );
}

/** One of the transcript's own rows, in the chat's look. */
export function LiveRowView({
  row,
  leader,
  helper = null,
}: {
  row: LiveRow;
  leader: InstanceView | null;
  helper?: Collaborator | null;
}) {
  const { t } = useTranslation();
  const { id, live } = row;
  switch (live.kind) {
    case 'message':
      return <MessageRow id={id} message={live} leader={leader} helper={helper} />;
    case 'run':
      return <RunLine id={id} run={live} />;
    case 'output':
      return <OutputLog id={id} chunks={live.chunks} />;
    case 'notice':
      return live.isError ? (
        <Alert id={id} title={live.text} />
      ) : (
        <SystemRow itemId={id}>{live.text}</SystemRow>
      );
    case 'failed':
      return <Alert id={id} title={t('teamLive.failedTurn')} detail={live.text || undefined} />;
    case 'subagent':
      return <SubagentRow id={id} call={live.call} steps={live.steps} />;
    case 'files':
      return <FileChangesRow id={id} call={live.call} files={live.files} />;
  }
}
