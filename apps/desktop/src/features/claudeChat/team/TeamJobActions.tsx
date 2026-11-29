import { useNavigate } from '@tanstack/react-router';
import { ArrowUpRight, Ellipsis, FileText, GitMerge, Pause, Play, Reply, X } from 'lucide-react';
import { type ReactNode, type RefObject, useCallback, useEffect, useRef, useState } from 'react';
import { Menu, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { accountOf, type Collaborator } from '@/features/team/collaborator';
import { canPause, canResume, isFinished, isWorking } from '@/features/team/jobState';
import { resumeCommand } from '@/features/team/resumeCommand';
import { useHost } from '@/ipc/DaemonProvider';
import { useTeamJobAction } from '@/ipc/mutations';
import type { TeamJob } from '@/ipc/types';
import { isWindows } from '@/lib/platform';
import { showToast } from '@/ui/Toast';
import { ChatButton, ChatIconButton } from '../kit/ChatButton';
import { ChatMenuItem, ChatMenuSeparator, ChatPopover, menuClass } from '../kit/ChatMenu';
import { ICON_SM } from '../kit/icons';
import { CancelConfirm } from './CancelConfirm';
import { CleanDialog } from './CleanDialog';
import { useJobNavigation } from './jobNavigation';
import { ReplyComposer } from './ReplyComposer';
import { ReportDrawer } from './ReportDrawer';
import styles from './TeamTaskCard.module.css';
import { useFocusKept } from './useFocusKept';

/** What each state offers: the next step first, the rest kept in a menu. */
export function nextSteps(job: TeamJob) {
  const isOver = isFinished(job.state);
  const hasConversation = Boolean(job.session);
  return {
    canControl: !isOver,
    canReport:
      isOver ||
      job.state === 'paused' ||
      job.state === 'review' ||
      job.state === 'changes_requested',
    canReview: job.state === 'done' && !job.cleaned,
    canReply:
      (job.state === 'done' ||
        job.state === 'failed' ||
        job.state === 'paused' ||
        job.state === 'review' ||
        job.state === 'changes_requested') &&
      hasConversation,
    canTakeOver: !isWorking(job.state) && hasConversation && !job.cleaned,
    canClean: isOver && !job.cleaned,
  };
}

/**
 * The one set of actions a task has wherever it shows, in the conversation, the panel and the
 * board: pause, resume and cancel while it runs; afterwards its report, a review by the leader,
 * a reply, taking it over in the helper, and cleaning up.
 */
export function TeamJobActions({
  job,
  title,
  collaborator,
  card,
  lead,
  children,
}: {
  job: TeamJob;
  title: string;
  /** Who does the task: an account can be opened and taken over; an agent resumed by hand. */
  collaborator: Collaborator;
  /** Where the focus goes when the buttons that had it go away. */
  card: RefObject<HTMLElement | null>;
  /** The step the state asks for first, such as a review's 驗收通過, before the rest. */
  lead?: ReactNode;
  /** More ways to go somewhere, before the menu. */
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const showError = useErrorToast();
  const nav = useJobNavigation();
  const host = useHost();
  const [isConfirming, setIsConfirming] = useState(false);
  const [isReplying, setIsReplying] = useState(false);
  const [isReportOpen, setIsReportOpen] = useState(false);
  const [isCleaning, setIsCleaning] = useState(false);
  const actions = useRef<HTMLDivElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const replyButton = useRef<HTMLButtonElement>(null);
  const options = { onError: (error: Error) => showError(error, { instanceId: accountOf(job) }) };
  const pause = useTeamJobAction('team.pause', options);
  const resume = useTeamJobAction('team.resume', options);
  const cancel = useTeamJobAction('team.cancel', options);
  const isBusy = pause.isPending || resume.isPending || cancel.isPending;
  const name = collaborator.name;
  const helper = collaborator.kind === 'account' ? collaborator.view : undefined;
  const resumeLine =
    collaborator.kind === 'agent' && !isWorking(job.state)
      ? resumeCommand(job, collaborator.agent?.kind ?? null, isWindows())
      : null;
  const copyResume = () => {
    if (!resumeLine) return;
    void host
      .copyText(resumeLine)
      .then(() =>
        showToast({
          title: t('team.next.resumeCopied'),
          description: t('team.next.resumeCopiedHint'),
          tone: 'success',
        }),
      )
      .catch((error: unknown) => showError(error));
  };
  const steps = nextSteps(job);
  const isResuming = canResume(job.state);
  const expectFocus = useFocusKept(
    actions,
    !steps.canControl,
    useCallback(
      () => actions.current?.querySelector<HTMLElement>('button') ?? card.current,
      [card],
    ),
  );
  useEffect(() => {
    if (!steps.canControl) setIsConfirming(false);
    if (!steps.canReply) setIsReplying(false);
  }, [steps.canControl, steps.canReply]);
  const cancelJob = cancel.mutate;
  const id = job.id;
  const confirmCancel = useCallback(() => {
    expectFocus(cancelButton.current);
    cancelJob({ job: id });
  }, [cancelJob, id, expectFocus]);
  const openHelper = () => {
    if (helper) void navigate({ to: '/accounts/$slot', params: { slot: helper.instance.slot } });
  };

  // Under review the decision leads; giving the task up waits in the menu.
  const isReviewing = job.state === 'review' || job.state === 'changes_requested';
  const menu = [
    steps.canReport && job.state === 'paused' ? 'report' : null,
    steps.canTakeOver && helper ? 'takeOver' : null,
    resumeLine ? 'resume' : null,
    helper ? 'open' : null,
    steps.canClean ? 'clean' : null,
    isReviewing && !job.cancelling ? 'cancel' : null,
  ].filter((key): key is string => key !== null);

  return (
    <>
      <div ref={actions} className={styles.actions}>
        {lead}
        {steps.canControl && (
          <>
            {/* One button that turns from pause into resume keeps the focus where it was. */}
            {(isWorking(job.state) || isResuming) && !job.cancelling && (
              <ChatButton
                isPending={
                  isResuming ? resume.isPending : pause.isPending || job.state === 'pausing'
                }
                isDisabled={isResuming ? isBusy : !canPause(job.state) && job.state !== 'pausing'}
                onPress={() =>
                  isResuming ? resume.mutate({ job: id }) : pause.mutate({ job: id })
                }
              >
                {isResuming ? <Play {...ICON_SM} /> : <Pause {...ICON_SM} />}
                {isResuming ? t('team.card.resume') : t('team.card.pause')}
              </ChatButton>
            )}
            {!isReviewing && !job.cancelling && (
              <ChatButton
                ref={cancelButton}
                variant="ghost"
                isDisabled={isBusy}
                onPress={() => setIsConfirming(true)}
              >
                <X {...ICON_SM} />
                {t('teamOrders.detail.cancel')}
              </ChatButton>
            )}
          </>
        )}
        {(isFinished(job.state) || job.state === 'review' || job.state === 'changes_requested') && (
          <ChatButton onPress={() => setIsReportOpen(true)}>
            <FileText {...ICON_SM} />
            {t('team.next.report')}
          </ChatButton>
        )}
        {steps.canReview && (
          <ChatButton variant="ghost" onPress={() => nav.askToReview(job)}>
            <GitMerge {...ICON_SM} />
            {t('team.next.review')}
          </ChatButton>
        )}
        {steps.canReply && (
          <ChatButton
            ref={replyButton}
            variant="ghost"
            aria-expanded={isReplying}
            onPress={() => setIsReplying((open) => !open)}
          >
            <Reply {...ICON_SM} />
            {t('team.next.reply', { helper: name })}
          </ChatButton>
        )}
        {children}
        <span className={styles.away}>
          {steps.canControl && job.state !== 'paused' && !isReviewing ? (
            helper && (
              <ChatButton variant="ghost" onPress={openHelper}>
                {t('team.card.open', { helper: name })}
                <ArrowUpRight {...ICON_SM} />
              </ChatButton>
            )
          ) : menu.length > 0 ? (
            <MenuTrigger>
              <ChatIconButton
                label={t('team.next.more')}
                size="small"
                isMuted
                icon={<Ellipsis {...ICON_SM} />}
              />
              <ChatPopover placement="bottom end" offset={4} width={220}>
                <Menu
                  aria-label={t('team.next.more')}
                  className={menuClass}
                  onAction={(key) => {
                    if (key === 'report') setIsReportOpen(true);
                    else if (key === 'takeOver') nav.takeOver(job);
                    else if (key === 'resume') copyResume();
                    else if (key === 'open') openHelper();
                    else if (key === 'clean') setIsCleaning(true);
                    else if (key === 'cancel') setIsConfirming(true);
                  }}
                >
                  {menu.includes('report') && (
                    <ChatMenuItem id="report" label={t('team.next.report')} />
                  )}
                  {menu.includes('takeOver') && (
                    <ChatMenuItem
                      id="takeOver"
                      label={t('team.next.takeOver', { helper: name })}
                      description={t('team.next.takeOverHintTrust', { helper: name })}
                    />
                  )}
                  {menu.includes('resume') && (
                    <ChatMenuItem
                      id="resume"
                      label={t('team.next.resumeInTerminal')}
                      description={t('team.next.resumeHint')}
                    />
                  )}
                  {menu.includes('open') && (
                    <ChatMenuItem id="open" label={t('team.card.open', { helper: name })} />
                  )}
                  {menu.includes('clean') && <ChatMenuSeparator />}
                  {menu.includes('clean') && (
                    <ChatMenuItem
                      id="clean"
                      label={t('team.next.clean')}
                      description={t('team.next.cleanHint')}
                    />
                  )}
                  {menu.includes('cancel') && <ChatMenuSeparator />}
                  {menu.includes('cancel') && (
                    <ChatMenuItem id="cancel" label={t('teamOrders.detail.cancel')} />
                  )}
                </Menu>
              </ChatPopover>
            </MenuTrigger>
          ) : null}
        </span>
        <CancelConfirm
          isOpen={isConfirming}
          title={title}
          helper={name}
          onOpenChange={setIsConfirming}
          onConfirm={confirmCancel}
        />
      </div>
      {isReplying && (
        <ReplyComposer
          job={job}
          helperName={name}
          onDone={() => {
            setIsReplying(false);
            replyButton.current?.focus();
          }}
        />
      )}
      <ReportDrawer
        job={job}
        helperName={name}
        isOpen={isReportOpen}
        onOpenChange={setIsReportOpen}
      />
      {steps.canClean && (
        <CleanDialog job={job} helperName={name} isOpen={isCleaning} onOpenChange={setIsCleaning} />
      )}
    </>
  );
}
