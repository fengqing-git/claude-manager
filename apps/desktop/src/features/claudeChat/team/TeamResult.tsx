import type { TFunction } from 'i18next';
import {
  CircleAlert,
  CirclePause,
  CirclePlay,
  MessageSquareQuote,
  MessageSquareText,
  ShieldAlert,
  ShieldCheck,
} from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { CollaboratorFace } from '@/features/team/CollaboratorFace';
import { collaboratorNamed } from '@/features/team/collaborator';
import { taskName, taskNames } from '@/features/team/orders/taskTitle';
import { useHostAgents, useInstances } from '@/ipc/queries';
import type { TeamJobState } from '@/ipc/types';
import { tightenPunctuation } from '@/lib/quotes';
import { useFormat } from '@/lib/useFormat';
import type { ToolChild } from '../chatModel';
import { ICON_SM } from '../kit/icons';
import { JobStateIcon, useStateWord } from './JobStateChip';
import { knownRefusal } from './refusal';
import { TaskLines, TaskLineView } from './TaskLineView';
import { TeamRefusal } from './TeamRefusal';
import styles from './TeamResult.module.css';
import { useTaskDetail } from './taskDetail';
import { teamToolOf } from './teamTools';
import {
  acceptedOf,
  answerOf,
  factoryOf,
  type HelperMessage,
  type HistoryLine,
  helpersOf,
  historyOf,
  messageSentOf,
  type TaskLine,
  taskAnswerOf,
  taskListOf,
  waitResultOf,
} from './toolResult';
import { useOpenTask, useTaskLookup } from './useTaskLookup';

/** Rows a list shows before the rest wait behind 「顯示其餘」. */
const SHOWN = 8;

/** One task as the answer showed it, opening the task as it is now. */
function Line({ line }: { line: TaskLine }) {
  const find = useTaskLookup();
  const open = useOpenTask();
  const detail = useTaskDetail();
  const job = find(line.job ?? line.id);
  return (
    <TaskLineView
      title={line.title || job?.title || ''}
      state={line.state}
      asks={line.asks}
      priority={line.priority}
      round={line.round}
      who={line.helper ? <span className={styles.helper}>{line.helper}</span> : null}
      detail={job ? detail(job) : undefined}
      onOpen={job ? () => open(job.id) : undefined}
    />
  );
}

function Lines({ lines, more = 0 }: { lines: readonly TaskLine[]; more?: number }) {
  const { t } = useTranslation();
  const [isAll, setIsAll] = useState(false);
  if (lines.length === 0) return <p className={styles.quiet}>{t('teamChat.result.empty')}</p>;
  const hidden = lines.length - SHOWN;
  return (
    <>
      <TaskLines label={t('teamChat.orders.list')} isScrolling={isAll && lines.length > 10}>
        {lines.slice(0, isAll ? undefined : SHOWN).map((line) => (
          <Line key={line.id} line={line} />
        ))}
      </TaskLines>
      {hidden > 0 && (
        <button
          type="button"
          className={styles.more}
          aria-expanded={isAll}
          onClick={() => setIsAll((all) => !all)}
        >
          {isAll ? t('teamChat.orders.showLess') : t('teamChat.orders.showRest', { count: hidden })}
        </button>
      )}
      {more > 0 && <p className={styles.quiet}>{t('teamChat.result.more', { count: more })}</p>}
    </>
  );
}

/** Words the main account wrote with the call, set off as a quote under what they are. */
function Quote({ label, text }: { label: string; text: string }) {
  if (!text.trim()) return null;
  return (
    <figure className={styles.quote}>
      <figcaption className={styles.quoteLabel}>{label}</figcaption>
      <blockquote className={styles.quoteText}>{text.trim()}</blockquote>
    </figure>
  );
}

function inputText(input: unknown, key: string): string {
  const value =
    typeof input === 'object' && input !== null
      ? (input as Record<string, unknown>)[key]
      : undefined;
  return typeof value === 'string' ? value : '';
}

/** 「開工中」 or 「已暫停派工」, the counts by state, and the tasks next in line. */
function Factory({ item }: { item: ToolChild }) {
  const { t } = useTranslation();
  const word = useStateWord();
  const factory = factoryOf(item.output);
  if (!factory) return null;
  const counts = Object.entries(factory.counts) as [TeamJobState, number][];
  return (
    <>
      <p className={styles.factory} data-running={factory.isRunning || undefined}>
        {factory.isRunning ? <CirclePlay {...ICON_SM} /> : <CirclePause {...ICON_SM} />}
        <span>
          {factory.isRunning
            ? t('teamChat.result.factoryRunning')
            : t('teamChat.result.factoryPaused')}
        </span>
      </p>
      {counts.length > 0 && (
        <p className={styles.counts}>
          {counts.map(([state, count]) => (
            <span key={state} className={styles.count}>
              <JobStateIcon state={state} size="glyph" />
              <span aria-hidden="true">
                {t('teamChat.orders.count', { count, state: word(state) })}
              </span>
            </span>
          ))}
        </p>
      )}
      {factory.next.length > 0 && (
        <section className={styles.section}>
          <h4 className={styles.heading}>{t('teamChat.result.next')}</h4>
          <Lines lines={factory.next} />
        </section>
      )}
    </>
  );
}

/** Each run, review and change of hands, in order: one line each. */
function History({ item }: { item: ToolChild }) {
  const { t } = useTranslation();
  const format = useFormat();
  const history = historyOf(item.output);
  if (!history) return null;
  let round = 1;
  let helper = '';
  const rows = history.entries.map((entry: HistoryLine, index) => {
    let text: string;
    let mark: ReactNode = null;
    let quote = '';
    switch (entry.kind) {
      case 'created':
        text = t('teamChat.result.history.created');
        break;
      case 'run':
        helper = entry.helper;
        text = t(
          entry.cause === 'fix' ? 'teamChat.result.history.runFix' : 'teamChat.result.history.run',
          { round, helper: entry.helper },
        );
        if (entry.workedSeconds > 0) {
          text += ` · ${t('teamChat.result.history.worked', { time: format.duration(entry.workedSeconds * 1000) })}`;
        }
        mark = entry.outcome && <JobStateIcon state={entry.outcome} size="glyph" />;
        break;
      case 'review':
        round = entry.round + 1;
        text = `${t('teamChat.result.history.review', { round: entry.round })} · ${t(
          entry.isAccepted
            ? 'teamChat.result.history.accepted'
            : entry.isCheck
              ? 'teamChat.result.history.sentBackByCheck'
              : 'teamChat.result.history.sentBack',
        )}`;
        mark = (
          <JobStateIcon state={entry.isAccepted ? 'done' : 'changes_requested'} size="glyph" />
        );
        quote = entry.text;
        break;
      case 'check':
        text = checkWords(entry, helper, t);
        mark = (
          <span className={styles.checkMark} data-passed={entry.outcome === 'passed' || undefined}>
            {entry.outcome === 'passed' ? <ShieldCheck /> : <ShieldAlert />}
          </span>
        );
        quote = entry.command;
        break;
      case 'question':
        text = t(
          entry.to === 'main'
            ? 'teamChat.result.history.askedMain'
            : 'teamChat.result.history.askedYou',
        );
        mark = <JobStateIcon state="waiting_answer" asks={entry.to} size="glyph" />;
        quote = entry.text;
        break;
      case 'answer':
        text = t(
          entry.isLeader
            ? 'teamChat.result.history.answeredMain'
            : 'teamChat.result.history.answeredYou',
        );
        quote = entry.text;
        break;
      case 'reassigned':
        text = t('teamChat.result.history.reassigned', { name: entry.from });
        break;
      case 'retry':
        text = entry.isAuto
          ? t('teamChat.result.history.retryAuto')
          : t(
              entry.isYours
                ? 'teamChat.result.history.retryYou'
                : 'teamChat.result.history.retryMain',
            );
        break;
      case 'cancelled':
        text = t(
          entry.isYours
            ? 'teamChat.result.history.cancelledYou'
            : 'teamChat.result.history.cancelledMain',
        );
        mark = <JobStateIcon state="cancelled" size="glyph" />;
        break;
      default: {
        const unknown: never = entry;
        return unknown;
      }
    }
    return (
      // biome-ignore lint/suspicious/noArrayIndexKey: a history never reorders.
      <li key={index} className={styles.event}>
        <span className={styles.eventMark} aria-hidden="true">
          {mark ?? <span className={styles.dot} />}
        </span>
        <span className={styles.eventText}>{text}</span>
        {entry.at && (
          <time className={styles.eventTime} dateTime={entry.at}>
            {format.relative(entry.at)}
          </time>
        )}
        {quote && <p className={styles.eventQuote}>{quote}</p>}
      </li>
    );
  });
  return <ol className={styles.history}>{rows}</ol>;
}

type CheckLine = Extract<HistoryLine, { kind: 'check' }>;

/** What the automatic check found and what followed: 「自動檢查沒通過，送回給 Lucky 修改」. */
function checkWords(check: CheckLine, helper: string, t: TFunction): string {
  switch (check.outcome) {
    case 'passed':
      return t('teamChat.result.history.checkPassed');
    case 'did_not_run':
      return t('teamChat.result.history.checkSkipped');
    case 'failed':
    case 'timed_out':
      switch (check.action) {
        case 'sent_back':
          return t('teamChat.result.history.checkSentBack', { helper });
        case 'needs_you':
          return t('teamChat.result.history.checkNeedsYou', { count: check.streak });
        case 'review':
          return t('teamChat.result.history.checkFailed');
        default: {
          const unknown: never = check.action;
          return unknown;
        }
      }
    default: {
      const unknown: never = check.outcome;
      return unknown;
    }
  }
}

/** Tasks an answer named, as a sentence names them: by the titles the task list knows. */
function useTaskNames(): (refs: readonly string[]) => string {
  const { t } = useTranslation();
  const format = useFormat();
  const find = useTaskLookup();
  return (refs) =>
    taskNames(
      t,
      refs.map((ref) => find(ref)?.title),
      format.list,
    );
}

/** A message that came with the answer: the task it is about, who, and the words. */
function Message({ message, isUser }: { message: HelperMessage; isUser: boolean }) {
  const { t } = useTranslation();
  const find = useTaskLookup();
  const job = find(message.job ?? message.id);
  const who = isUser
    ? t('teamChat.result.userMessage', { helper: message.helper })
    : t('teamChat.result.messageFrom', { helper: message.helper });
  return (
    <figure className={styles.quote}>
      <figcaption className={styles.quoteLabel}>
        {isUser ? (
          <MessageSquareQuote aria-hidden="true" />
        ) : (
          <MessageSquareText aria-hidden="true" />
        )}
        {job ? `${taskName(t, job.title)} · ${who}` : who}
      </figcaption>
      <blockquote className={styles.quoteText}>{message.text}</blockquote>
    </figure>
  );
}

/**
 * What a wait came back with: where each task stands, what the helpers wrote and what the user
 * told them, in the order it was sent.
 */
function Wait({ item }: { item: ToolChild }) {
  const { t } = useTranslation();
  const result = waitResultOf(item.output);
  if (!result) return null;
  const messages = [
    ...result.messages.map((message) => ({ message, isUser: false })),
    ...result.userMessages.map((message) => ({ message, isUser: true })),
  ].sort((a, b) => a.message.sentAt.localeCompare(b.message.sentAt));
  return (
    <>
      {result.tasks.length > 0 && <Lines lines={result.tasks} />}
      {messages.map(({ message, isUser }, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: a wait's messages never change.
        <Message key={index} message={message} isUser={isUser} />
      ))}
      {result.notFound.length > 0 && (
        <p className={styles.quiet}>
          {t('teamChat.result.notFound', { count: result.notFound.length })}
        </p>
      )}
    </>
  );
}

/** 「「報表」可以開始了」: waiting tasks an acceptance set free. */
function Unblocked({ refs }: { refs: readonly string[] }) {
  const { t } = useTranslation();
  const names = useTaskNames();
  if (refs.length === 0) return null;
  return (
    <p className={styles.quiet}>
      {tightenPunctuation(t('teamChat.result.unblocked', { tasks: names(refs) }))}
    </p>
  );
}

/** One task after the call changed it, with the words the call carried. */
function Changed({ item }: { item: ToolChild }) {
  const { t } = useTranslation();
  const tool = teamToolOf(item.tool);
  const answer = taskAnswerOf(item.output);
  if (!answer) return null;
  const quotes: [string, string][] = [];
  if (tool === 'send_back')
    quotes.push([t('teamChat.result.feedback'), inputText(item.input, 'feedback')]);
  if (tool === 'accept') quotes.push([t('teamChat.result.note'), inputText(item.input, 'note')]);
  if (tool === 'reply' || tool === 'resume') {
    quotes.push([t('teamChat.result.message'), inputText(item.input, 'message')]);
  }
  if (tool === 'message_task')
    quotes.push([t('teamChat.result.message'), inputText(item.input, 'text')]);
  if (tool === 'answer')
    quotes.push([t('teamChat.result.answer'), inputText(item.input, 'answer')]);
  return (
    <>
      <TaskLines label={t('teamChat.result.now')}>
        <Line line={answer} />
      </TaskLines>
      {quotes.map(([label, text]) => (
        <Quote key={label} label={label} text={text} />
      ))}
      {tool === 'retry' && answer.helper && (
        <p className={styles.quiet}>{t('teamChat.result.retryNext', { helper: answer.helper })}</p>
      )}
      <Unblocked refs={answer.unblocked} />
    </>
  );
}

/** Several tasks accepted in one call: those accepted as they are now, and why any was not. */
function Accepted({ item }: { item: ToolChild }) {
  const { t } = useTranslation();
  const find = useTaskLookup();
  const answer = acceptedOf(item.output);
  if (!answer) return null;
  const accepted = answer.results.flatMap((result) => (result.isAccepted ? [result.line] : []));
  const refused = answer.results.flatMap((result) => (result.isAccepted ? [] : [result]));
  const nameOf = (ref: string) => {
    const job = find(ref);
    return job ? taskName(t, job.title) : t('teamChat.task.some', { count: 1 });
  };
  return (
    <>
      {accepted.length > 0 && (
        <TaskLines label={t('teamChat.result.accepted')}>
          {accepted.map((line) => (
            <Line key={line.id} line={line} />
          ))}
        </TaskLines>
      )}
      {refused.length > 0 && (
        <ul className={styles.refusedList} aria-label={t('teamChat.result.notAccepted')}>
          {refused.map((result, index) => {
            const task = nameOf(result.ref);
            const sentence =
              knownRefusal('accept', task, result.error, t) ??
              t('teamChat.refused.accept', { task });
            return (
              // biome-ignore lint/suspicious/noArrayIndexKey: an answer never changes.
              <li key={index} className={styles.refused} title={result.error || undefined}>
                <CircleAlert aria-hidden="true" />
                <span>{tightenPunctuation(sentence)}</span>
              </li>
            );
          })}
        </ul>
      )}
      <Quote label={t('teamChat.result.note')} text={inputText(item.input, 'note')} />
      <Unblocked refs={answer.unblocked} />
    </>
  );
}

/** Who may work on the tasks: each with how busy it is and whether it can start now. */
function Helpers({ item }: { item: ToolChild }) {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  const helpers = helpersOf(item.output) ?? [];
  if (helpers.length === 0) return <p className={styles.quiet}>{t('teamChat.result.noHelpers')}</p>;
  return (
    <ul className={styles.helpers}>
      {helpers.map((helper) => (
        <li key={`${helper.isAgent}:${helper.name}`} className={styles.helperRow}>
          <span className={styles.helperFace} aria-hidden="true">
            <CollaboratorFace
              collaborator={collaboratorNamed(helper.name, instances, agents)}
              size="tiny"
            />
          </span>
          <span className={styles.helperName}>{helper.name}</span>
          <span className={styles.helperDetail}>{helper.detail}</span>
          <span className={styles.helperLoad} data-ready={helper.isReady || undefined}>
            {helper.isReady
              ? helper.limit === null
                ? t('teamChat.result.helperBusy', { count: helper.active })
                : t('teamChat.result.helperLoad', { active: helper.active, limit: helper.limit })
              : t(helper.isAgent ? 'teamChat.result.agentDown' : 'teamChat.result.accountDown')}
          </span>
        </li>
      ))}
    </ul>
  );
}

/** A message that went to a task's worker: the task, the words, and whether it arrived. */
function Sent({ item }: { item: ToolChild }) {
  const { t } = useTranslation();
  const find = useTaskLookup();
  const sent = messageSentOf(item.output);
  if (!sent) return null;
  const job = find(sent.job);
  return (
    <>
      {job && (
        <TaskLines label={t('teamChat.result.now')}>
          <Line
            line={{
              id: job.id,
              job: job.id,
              title: job.title,
              state: null,
              priority: job.priority,
              helper: job.helperName || null,
              round: 0,
            }}
          />
        </TaskLines>
      )}
      <Quote label={t('teamChat.result.message')} text={inputText(item.input, 'text')} />
      {sent.delivery && (
        <p className={styles.quiet}>{t(`teamChat.result.delivery.${sent.delivery}`)}</p>
      )}
    </>
  );
}

/** An answer in no shape the app knows: its words when they are words, never its JSON. */
function Plain({ item }: { item: ToolChild }) {
  const words = item.output.trim();
  if (!words || answerOf(words)) return null;
  return <p className={styles.plain}>{words.slice(0, 2000)}</p>;
}

/**
 * Under a work-order call's line: what it answered, in the task list's own shapes rather than
 * the JSON the main account read. Null when the answer is not one of them, so the call keeps
 * its plain body.
 */
export function teamResultOf(item: ToolChild): ReactNode {
  const tool = teamToolOf(item.tool);
  if (tool === null || tool === 'delegate' || tool === 'create_tasks') return null;
  if (item.state === 'error') return <TeamRefusal item={item} />;
  if (item.state !== 'done') return null;
  switch (tool) {
    case 'helpers':
      return helpersOf(item.output) ? <Helpers item={item} /> : <Plain item={item} />;
    case 'list_tasks': {
      const list = taskListOf(item.output);
      return list ? <Lines lines={list.tasks} more={list.more} /> : <Plain item={item} />;
    }
    case 'factory':
      return factoryOf(item.output) ? <Factory item={item} /> : <Plain item={item} />;
    case 'history':
      return historyOf(item.output) ? <History item={item} /> : <Plain item={item} />;
    case 'wait':
      return waitResultOf(item.output) ? <Wait item={item} /> : <Plain item={item} />;
    case 'message_task':
      return messageSentOf(item.output) ? <Sent item={item} /> : <Plain item={item} />;
    case 'accept':
      if (acceptedOf(item.output)) return <Accepted item={item} />;
      return taskAnswerOf(item.output) ? <Changed item={item} /> : <Plain item={item} />;
    default:
      return taskAnswerOf(item.output) ? <Changed item={item} /> : <Plain item={item} />;
  }
}

/** The body itself, with the room the chat gives a call's body. */
export function TeamResult({ children }: { children: ReactNode }) {
  return <div className={styles.result}>{children}</div>;
}
