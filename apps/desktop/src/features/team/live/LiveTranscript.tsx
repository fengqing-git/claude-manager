import '@/features/claudeChat/chatTheme.css';
import { CircleAlert } from 'lucide-react';
import { type ReactNode, useCallback, useMemo, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { TranscriptFrame } from '@/features/claudeChat/ChatTranscript';
import { DotsSpinner } from '@/features/claudeChat/kit/DotsSpinner';
import { ICON_SM } from '@/features/claudeChat/kit/icons';
import { StatusLine } from '@/features/claudeChat/StatusLine';
import type { Row } from '@/features/claudeChat/transcript/rows';
import { useHostAgents, useInstances } from '@/ipc/queries';
import type { TeamJob, TeamJobEvent } from '@/ipc/types';
import { collaboratorOf } from '../collaborator';
import { isWorking } from '../jobState';
import { useAfter } from '../orders/useAfter';
import { LivePlan } from './LivePlan';
import { LiveRowView } from './LiveRowView';
import styles from './LiveTranscript.module.css';
import { useLiveAnnouncement } from './liveAnnounce';
import { isLiveRow } from './liveModel';
import { MAX_EVENTS } from './transcriptStore';
import type { JobTranscript } from './useJobTranscript';
import { useLiveView } from './useLiveView';
import { useRowArrivals } from './useRowArrivals';

const NO_EVENTS: readonly TeamJobEvent[] = [];

/** The item a row shows first, which its drawn element names. */
function firstItemOf(row: Row): string {
  switch (row.kind) {
    case 'tools':
    case 'tasks':
    case 'teamSteps':
      return row.tools[0]?.id ?? row.id;
    case 'teamTask':
      return row.tool.id;
    default:
      return row.id;
  }
}
const noTerminal = () => {};

function Placeholder({ children, isBusy }: { children: ReactNode; isBusy?: boolean }) {
  return (
    <div className={styles.placeholder} aria-busy={isBusy || undefined}>
      {children}
    </div>
  );
}

/**
 * What the helper does and says on a task, drawn as the chat draws a conversation and kept
 * current while it works. It follows the newest row unless the person scrolled up; earlier pages
 * come on request. Assistive technology hears a short summary at most every few seconds.
 */
export function LiveTranscript({
  job,
  transcript,
  isCompact = false,
}: {
  job: TeamJob;
  transcript: JobTranscript;
  isCompact?: boolean;
}) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const { state, loadEarlier, retry } = transcript;
  const isRunning = isWorking(job.state);
  const events = state?.events ?? NO_EVENTS;
  const view = useLiveView(events, isRunning);
  const helper = job.helperName;
  const announcement = useLiveAnnouncement(events, helper, isRunning);
  const leader = instances?.find((candidate) => candidate.instance.id === job.leader) ?? null;
  const { data: agents } = useHostAgents();
  const { helper: helperId, agent } = job;
  // The same object while nothing about the helper changes, so the rows are not drawn again.
  const collaborator = useMemo(
    () => collaboratorOf({ helper: helperId, agent, helperName: helper }, instances, agents),
    [helperId, agent, helper, instances, agents],
  );
  const renderRow = useCallback(
    (row: Row) =>
      isLiveRow(row) ? <LiveRowView row={row} leader={leader} helper={collaborator} /> : undefined,
    [leader, collaborator],
  );

  const isLoading = !state || (state.status === 'loading' && events.length === 0);
  const isSlow = useAfter(isLoading);
  const box = useRef<HTMLDivElement>(null);
  // What the helper does next comes in gently; what it had done when the view opened just shows.
  useRowArrivals(
    box,
    useMemo(() => view.rows.map(firstItemOf), [view.rows]),
    !isLoading,
  );
  let body: ReactNode;
  if (isLoading) {
    body = isSlow ? (
      <Placeholder isBusy>
        <span>{t('teamLive.loading')}</span>
      </Placeholder>
    ) : (
      <Placeholder isBusy>{null}</Placeholder>
    );
  } else if (state.status === 'failed') {
    body = (
      <Placeholder>
        <CircleAlert {...ICON_SM} />
        <span>{t('teamLive.failed')}</span>
        <button type="button" className={styles.retry} onClick={retry}>
          {t('teamLive.retry')}
        </button>
      </Placeholder>
    );
  } else if (events.length === 0) {
    body = (
      <Placeholder>
        {isRunning ? <DotsSpinner isSmall /> : null}
        <span>{isRunning ? t('teamLive.waiting', { helper }) : t('teamLive.empty')}</span>
      </Placeholder>
    );
  } else {
    const canLoadEarlier = state.hasEarlier && events.length < MAX_EVENTS;
    const isTrimmed = !state.hasEarlier && (events[0]?.seq ?? 1) > 1;
    const note = isTrimmed
      ? t('teamLive.trimmed')
      : state.hasEarlier && !canLoadEarlier
        ? t('teamLive.capped')
        : null;
    body = (
      <TranscriptFrame
        tabId={`team-live-${job.id}`}
        rows={view.rows}
        isRunning={isRunning}
        isLive={false}
        onShowTerminal={noTerminal}
        renderRow={renderRow}
        hasEarlier={canLoadEarlier}
        onEarlier={loadEarlier}
        isCompact={isCompact}
        label={t('teamLive.region', { helper })}
        header={note && <p className={styles.note}>{note}</p>}
        footer={
          <>
            {/* The summary below speaks for it; its own status would speak at every call. */}
            {isRunning && (
              <div aria-hidden="true">
                <StatusLine
                  startedAt={view.runStartedAt}
                  tokens={0}
                  isAwaiting={false}
                  isHidden={view.isStepShown}
                  activity={view.isThinking ? undefined : t('teamLive.working')}
                />
              </div>
            )}
            <LivePlan plan={view.todos} isRunning={isRunning} isCompact={isCompact} />
          </>
        }
      />
    );
  }

  return (
    <div ref={box} className={styles.transcript} data-compact={isCompact || undefined}>
      {body}
      <div className="visually-hidden" role="status" aria-live="polite">
        {announcement}
      </div>
    </div>
  );
}
