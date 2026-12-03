import { CircleAlert, FileText } from 'lucide-react';
import { type ReactNode, useCallback, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { LinkAccountProvider, useOpenWebLink } from '@/features/accounts/browser/webLinks';
import { Files } from '@/features/claudeChat/crew/CrewCallCard';
import { Markdown } from '@/features/claudeChat/Markdown';
import { useCrewTask } from '@/ipc/crewQueries';
import type { CrewGoal, CrewProject, CrewTask } from '@/ipc/types';
import { ChatWaits } from '../chat/ChatWaits';
import conversation from '../chat/Conversation.module.css';
import { showPane, useOwnTerminal, usePaneView } from '../chat/chatPane';
import { TerminalPane } from '../chat/TerminalPane';
import { taskChatKey, useWatchedChat } from '../chat/watchedChat';
import { GiveFolder } from '../project/GiveFolder';
import { AgentTranscript } from './AgentTranscript';
import { QuestionCard } from './QuestionCard';
import { ReportCard } from './ReportCard';
import { TaskChat } from './TaskChat';
import { TaskComposer, useAnswer } from './TaskComposer';
import { TaskHeader } from './TaskHeader';
import styles from './TaskView.module.css';
import { chatOf } from './taskModel';
import { useTaskActions } from './useTaskActions';

/** What the member was asked, while there is nothing it did to show. */
function Brief({ task }: { task: CrewTask }) {
  const { t } = useTranslation();
  const { data: detail } = useCrewTask(task.id);
  const openWebLink = useOpenWebLink();
  const openLink = useCallback((url: string) => openWebLink(url), [openWebLink]);
  return (
    <div className={styles.brief}>
      <h3 className={styles.briefHead}>
        <FileText size={14} strokeWidth={1.8} aria-hidden="true" />
        {t('crew.task.brief')}
      </h3>
      {detail?.spec && (
        <div className={styles.spec}>
          <Markdown text={detail.spec} onLink={openLink} />
        </div>
      )}
    </div>
  );
}

/** Why a closed task's worktree is still there. */
function KeptLine({ task }: { task: CrewTask }) {
  const { t } = useTranslation();
  const { data: detail } = useCrewTask(task.id);
  if (!detail?.kept) return null;
  return <p className={styles.kept}>{t('crew.task.kept', { reason: detail.kept })}</p>;
}

/**
 * One task's conversation, beside 監工's or in the middle: what the member does and says, and
 * under it what it asks or reported and the box that reaches it in any state.
 */
export function TaskView({
  project,
  goal,
  task,
  at,
  onBack,
  onMove,
  onOpen,
}: {
  project: CrewProject;
  goal: CrewGoal | undefined;
  task: CrewTask;
  at: 'side' | 'middle';
  onBack: () => void;
  onMove: (to: 'side' | 'middle') => void;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const field = useRef<HTMLTextAreaElement>(null);
  const focusBox = useCallback(() => field.current?.focus({ preventScroll: true }), []);
  const chatKey = useWatchedChat(taskChatKey(task.id), chatOf(task), task.state);
  const showTerminal = useOwnTerminal(chatKey);
  const view = usePaneView(chatKey, focusBox);
  const actions = useTaskActions(task);
  const answer = useAnswer(task);
  const { question } = task;
  // 監工's question is answered here only once the person says so.
  const [steppedIn, setSteppedIn] = useState<string | null>(null);
  const isAnswering =
    task.state === 'asking' &&
    question !== undefined &&
    (question.to === 'you' || steppedIn === question.id);
  const isAccount = 'account' in task.worker;
  const hasChat = isAccount && (task.chat !== undefined || task.session !== undefined);
  // A terminal only while its program runs; the conversation stays either way.
  const hasTerminal = isAccount && task.chat !== undefined;
  const showsTerminal = hasTerminal && view.showsTerminal;
  // Whose links these are, the account that took the task up first; an agent's are nobody's.
  const linkAccount =
    task.chat?.instance ?? ('account' in task.worker ? task.worker.account : null);

  let body: ReactNode;
  if (hasChat) {
    body = (
      <TaskChat task={task} chatKey={chatKey} onShowTerminal={showTerminal} onFocusBox={focusBox} />
    );
  } else if (task.hasTranscript) body = <AgentTranscript task={task} />;
  else body = <Brief task={task} />;

  return (
    <LinkAccountProvider value={linkAccount}>
      <section
        className={styles.view}
        data-at={at}
        aria-label={t('crew.task.panel', { title: task.title })}
      >
        <TaskHeader
          project={project}
          task={task}
          at={at}
          backTo={
            at === 'side'
              ? t('crew.rail.title')
              : t('crew.task.backToLead', { title: goal?.title || t('crew.lead.name') })
          }
          pane={hasTerminal ? view.pane : null}
          onPane={(pane) => showPane(chatKey, pane)}
          actions={actions}
          onBack={onBack}
          onMove={onMove}
          onOpen={onOpen}
        />
        <div className={conversation.views}>
          <div
            className={conversation.chatView}
            data-covered={showsTerminal || undefined}
            data-switched={view.hasSwitched || undefined}
            inert={showsTerminal}
          >
            <div className={conversation.conversation}>{body}</div>
            <div className={styles.foot}>
              {actions.problem && (
                <section className={styles.problem} role="alert">
                  <p className={styles.problemHead}>
                    <CircleAlert size={15} strokeWidth={2} aria-hidden="true" />
                    {t(
                      actions.problem.result === 'conflict'
                        ? 'crew.merge.conflict'
                        : 'crew.merge.refused',
                    )}
                  </p>
                  {actions.problem.files && actions.problem.files.length > 0 && (
                    <Files files={actions.problem.files} />
                  )}
                  {actions.problem.reason && (
                    <p className={styles.problemText}>{actions.problem.reason}</p>
                  )}
                  {actions.problem.result === 'conflict' && (
                    <p className={styles.problemText}>{t('crew.merge.conflictHint')}</p>
                  )}
                </section>
              )}
              {isAccount && task.chat && <ChatWaits chatKey={chatKey} />}
              {(task.state === 'done' || (task.state === 'closed' && task.outcome)) && (
                <ReportCard task={task} />
              )}
              {task.state === 'stopped' && task.stop?.detail && (
                <p className={styles.detail}>{task.stop.detail}</p>
              )}
              {task.state === 'waiting' && task.wait?.wider && (
                <GiveFolder project={project.id} wider={task.wait.wider} />
              )}
              {task.state === 'closed' && task.worktree && <KeptLine task={task} />}
              {task.state === 'asking' && question && (
                <QuestionCard
                  key={question.id}
                  question={question}
                  isAnswering={isAnswering}
                  isPending={answer.isPending}
                  onAnswer={(words) => answer.answer(words, focusBox)}
                  onStepIn={() => {
                    setSteppedIn(question.id);
                    focusBox();
                  }}
                />
              )}
              <TaskComposer
                key={task.id}
                task={task}
                answering={isAnswering}
                isAnswerPending={answer.isPending}
                fieldRef={field}
                onAnswer={answer.answer}
                onStop={actions.stop}
                isStopping={actions.isStopping}
              />
            </div>
          </div>
          {hasTerminal && view.hasTerminal && (
            <div
              className={conversation.terminalView}
              data-covered={!showsTerminal || undefined}
              data-switched={view.hasSwitched || undefined}
              inert={!showsTerminal}
            >
              <TerminalPane
                chatKey={chatKey}
                host={task.host}
                instance={task.chat?.instance}
                label={t('crew.terminal.taskLabel', { title: task.title })}
                name={task.workerName}
                isShown={showsTerminal}
                onBack={() => showPane(chatKey, 'chat')}
              />
            </div>
          )}
        </div>
      </section>
    </LinkAccountProvider>
  );
}
