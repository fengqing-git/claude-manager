import { MessageSquareText } from 'lucide-react';
import { type RefObject, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { commandOf } from '@/features/accounts/accountStatus';
import { kindLabel } from '@/features/team/agentKind';
import { CollaboratorFace } from '@/features/team/CollaboratorFace';
import { type Collaborator, collaboratorOf } from '@/features/team/collaborator';
import { elapsedMs, isWorking } from '@/features/team/jobState';
import { useHostAgents, useInstances } from '@/ipc/queries';
import { formatElapsed } from '../format';
import { ChatButton } from '../kit/ChatButton';
import { DotsSpinner } from '../kit/DotsSpinner';
import { ICON_SM } from '../kit/icons';
import { Caret, RunFacts, revealInList } from '../tasks/TaskCard';
import taskStyles from '../tasks/TaskCard.module.css';
import { TaskRun } from '../tasks/TaskRun';
import type { TaskRunWords } from '../tasks/useTaskRun';
import { useTaskRun } from '../tasks/useTaskRun';
import { JobStateChip } from './JobStateChip';
import { LatestStep } from './LatestStep';
import type { PanelRow } from './panelRows';
import { JobFacts, JobReport } from './TeamCardParts';
import { TeamJobActions } from './TeamJobActions';
import cardStyles from './TeamTaskCard.module.css';
import styles from './TeamTaskRow.module.css';
import { delegateInput } from './teamTools';

const FLASH_MS = 1400;

type TeamRow = Extract<PanelRow, { kind: 'team' }>;

function Details({
  row,
  helper,
  title,
  run,
  head,
  onShowInChat,
}: {
  row: TeamRow;
  helper: Collaborator;
  title: string;
  run: TaskRunWords | null;
  head: RefObject<HTMLButtonElement | null>;
  onShowInChat: (job: string) => void;
}) {
  const { t } = useTranslation();
  const { job } = row;
  const input = delegateInput(row.ref.input);
  const facts = [
    t('chat.tasks.kindTeam'),
    helper.name,
    helper.kind === 'account'
      ? commandOf(helper.view)
      : helper.kind === 'agent'
        ? helper.agent
          ? kindLabel(helper.agent, t)
          : t('team.agents.kind.custom')
        : '',
  ].filter(Boolean);
  return (
    <div className={taskStyles.details}>
      <div className={taskStyles.about}>
        <div className={taskStyles.facts}>{facts.join(' · ')}</div>
        {run && (
          <RunFacts
            task={{ model: job.model ?? input.model, effort: job.effort ?? null }}
            run={run}
          />
        )}
      </div>
      {isWorking(job.state) && job.step && <LatestStep step={job.step} />}
      {job.note && (
        <p className={cardStyles.note} data-tone={job.state}>
          {job.note}
        </p>
      )}
      {job.state === 'done' && job.summary && <JobReport summary={job.summary} />}
      <JobFacts branch={job.branch} changedFiles={job.changedFiles} />
      {input.task.trim() && (
        <div className={taskStyles.section}>
          <div className={taskStyles.label}>{t('team.card.task')}</div>
          <pre className={taskStyles.code}>{input.task}</pre>
        </div>
      )}
      <div className={styles.actions}>
        <TeamJobActions job={job} title={title} collaborator={helper} card={head}>
          <ChatButton variant="ghost" onPress={() => onShowInChat(job.id)}>
            <MessageSquareText {...ICON_SM} />
            {t('chat.tasks.showInChat')}
          </ChatButton>
        </TeamJobActions>
      </div>
    </div>
  );
}

/**
 * A task handed to another account, as one row of the background tasks panel: the helper's
 * face, the task, its state and time, opening to the same facts and actions as its card.
 */
export function TeamTaskRow({
  tabId,
  row,
  now,
  isExpanded,
  focusSerial,
  onToggle,
  onShowInChat,
}: {
  tabId: string;
  row: TeamRow;
  now: number;
  isExpanded: boolean;
  focusSerial: number | null;
  onToggle: () => void;
  onShowInChat: (job: string) => void;
}) {
  const { t } = useTranslation();
  const { job } = row;
  const input = delegateInput(row.ref.input);
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  const helper = collaboratorOf(job, instances, agents);
  const helperName = helper.name;
  const title = job.title || input.title || t('team.card.untitled');
  const run = useTaskRun(tabId)({
    model: job.model ?? input.model,
    effort: job.effort ?? input.effort,
  });
  const head = useRef<HTMLButtonElement>(null);
  const panel = useId();
  const [isFlashing, setIsFlashing] = useState(false);
  const [hasOpened, setHasOpened] = useState(isExpanded);

  useEffect(() => {
    if (isExpanded) setHasOpened(true);
  }, [isExpanded]);

  useEffect(() => {
    if (focusSerial === null || !head.current) return;
    head.current.focus({ preventScroll: true });
    revealInList(head.current);
    setIsFlashing(true);
    const timer = window.setTimeout(() => setIsFlashing(false), FLASH_MS);
    return () => window.clearTimeout(timer);
  }, [focusSerial]);

  return (
    <li
      className={taskStyles.task}
      data-state={job.state}
      data-open={isExpanded || undefined}
      data-flash={isFlashing || undefined}
    >
      <button
        ref={head}
        type="button"
        className={taskStyles.head}
        aria-expanded={isExpanded}
        aria-controls={panel}
        onClick={onToggle}
      >
        <Caret isOpen={isExpanded} />
        <CollaboratorFace collaborator={helper} />
        <span className={styles.titles}>
          <span className={taskStyles.title} title={title}>
            <span className="visually-hidden">
              {t('team.card.label', { helper: helperName, title })}
            </span>
            <span aria-hidden="true">{title}</span>
          </span>
          <span className={styles.who}>
            <span aria-hidden="true">
              {helper.kind === 'account' ? `${helperName} · ${commandOf(helper.view)}` : helperName}
            </span>
            {run && <TaskRun run={run} className={styles.run} />}
          </span>
        </span>
        {job.state === 'working' ? (
          <DotsSpinner isSmall label={t('chat.tasks.working')} />
        ) : (
          // Ended well needs no word: the section says so, as for the other tasks.
          job.state !== 'done' && <JobStateChip state={job.state} />
        )}
        <span className={taskStyles.time}>{formatElapsed(elapsedMs(job, now))}</span>
      </button>
      <div id={panel} className={taskStyles.fold} inert={!isExpanded}>
        <div className={taskStyles.foldInner}>
          {hasOpened && (
            <Details
              row={row}
              helper={helper}
              title={title}
              run={run}
              head={head}
              onShowInChat={onShowInChat}
            />
          )}
        </div>
      </div>
    </li>
  );
}
