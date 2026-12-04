import {
  ArrowLeftRight,
  ChevronDown,
  ChevronLeft,
  Ellipsis,
  GitMerge,
  Maximize2,
  Minimize2,
  Play,
  Square,
  Zap,
} from 'lucide-react';
import { useState } from 'react';
import { Button as AriaButton, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { PaneSwitch } from '@/features/claudeChat/ChatPaneSwitch';
import type { ChatPane } from '@/features/claudeChat/chatModel';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useCrewOpenTasks, useCrewTask } from '@/ipc/crewQueries';
import { useHost } from '@/ipc/DaemonProvider';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { IconButton } from '@/ui/IconButton';
import { announce } from '@/ui/LiveRegion';
import { Menu, MenuItem, MenuSection, MenuSeparator } from '@/ui/Menu';
import { useMemberStanding } from '../chat/useCrewMentions';
import { needsAuthorization } from '../model/engines';
import { taskLine } from '../model/taskWords';
import { isAccount } from '../model/workers';
import { MemberAvatar } from '../people/MemberAvatar';
import { TaskFace } from '../people/TaskFace';
import { useRecentTasks } from '../recentTasks';
import { EngineFixButton } from '../ui/EngineFixButton';
import { TalkButton } from '../ui/TalkButton';
import { useRunsWith } from '../useRunsWith';
import { useWordContext } from '../useWordContext';
import styles from './TaskHeader.module.css';
import { hasWorkToMerge, offersOf } from './taskModel';
import type { TaskActions } from './useTaskActions';

/**
 * Over a task's conversation: the way back, the tasks looked at lately, who does it and how it
 * goes, and what the person can do about it.
 */
export function TaskHeader({
  project,
  task,
  at,
  backTo,
  pane,
  onPane,
  actions,
  onBack,
  onMove,
  onOpen,
}: {
  project: CrewProject;
  task: CrewTask;
  at: 'side' | 'middle';
  /** What going back shows: the list, or a goal's conversation. */
  backTo: string;
  /** Which of its two views shows; null for a task with only one. */
  pane: ChatPane | null;
  onPane: (pane: ChatPane) => void;
  actions: TaskActions;
  onBack: () => void;
  /** Between the side and the middle. */
  onMove: (to: 'side' | 'middle') => void;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const context = useWordContext(project);
  const member = context.memberOf(task.member);
  const { text, tone } = taskLine(task, context, t, true);
  const { data: detail } = useCrewTask(task.id);
  const runs = useRunsWith({ ...task, tier: task.tier ?? detail?.tier });
  const tier = runs.speed;
  const who = [task.memberName, task.workerName].filter(Boolean).join(' · ');
  return (
    <header className={styles.header} data-at={at}>
      <div className={styles.bar}>
        <AriaButton className={styles.back} onPress={onBack}>
          <ChevronLeft size={15} strokeWidth={2} aria-hidden="true" />
          <span className={styles.backName}>{backTo}</span>
        </AriaButton>
        <RecentMenu project={project} task={task} onOpen={onOpen} />
        <span className={styles.spacer} />
        {pane !== null && (
          <PaneSwitch
            value={pane}
            onChange={onPane}
            className={styles.panes}
            labelClassName={styles.paneName}
          />
        )}
        <IconButton
          label={t(at === 'side' ? 'crew.task.enlarge' : 'crew.task.shrink')}
          icon={at === 'side' ? <Maximize2 /> : <Minimize2 />}
          size="small"
          onPress={() => onMove(at === 'side' ? 'middle' : 'side')}
        />
        <MoreMenu task={task} />
      </div>
      <div className={styles.who}>
        <TaskFace
          project={project.id}
          member={member}
          task={task}
          size={36}
          tone={task.state === 'working' || tone === 'you' ? tone : undefined}
        />
        <div className={styles.words}>
          <h2 className={styles.title} title={task.title} tabIndex={-1} data-task-title>
            {task.title}
            {task.ref && <span className={styles.ref}>{task.ref}</span>}
          </h2>
          <p className={styles.line} data-tone={tone}>
            <span className={styles.name}>{who}</span>
            <span className={styles.state} title={text}>
              {text}
            </span>
          </p>
          <p className={styles.setup}>
            <span className={styles.runs} title={runs.words.sentence} aria-hidden="true">
              {[runs.words.model, runs.words.effort].filter(Boolean).join(' · ')}
            </span>
            <span className="visually-hidden">{runs.words.sentence}</span>
            {tier && (
              <span className={styles.tier}>
                <Zap aria-hidden="true" />
                <span className="visually-hidden">{t('crew.task.speed')}</span>
                {tier}
              </span>
            )}
          </p>
        </div>
        {task.state === 'waiting' &&
          isAccount(task.worker) &&
          needsAuthorization(context.workerOf(task)) && (
            <EngineFixButton account={task.worker.account} engine="desktop" />
          )}
      </div>
      <ActionRow project={project} task={task} actions={actions} />
    </header>
  );
}

/** The tasks looked at lately in this project, the one shown aside. */
function RecentMenu({
  project,
  task,
  onOpen,
}: {
  project: CrewProject;
  task: CrewTask;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const context = useWordContext(project);
  const { data: tasks } = useCrewOpenTasks(project.id);
  const recents = useRecentTasks(project.id)
    .filter((id) => id !== task.id)
    .flatMap((id) => tasks?.find((one) => one.id === id) ?? []);
  if (recents.length === 0) return null;
  return (
    <MenuTrigger>
      <AriaButton className={styles.recent} aria-label={t('crew.task.recent')}>
        <ChevronDown size={14} strokeWidth={2} aria-hidden="true" />
      </AriaButton>
      <Menu
        aria-label={t('crew.task.recent')}
        placement="bottom start"
        onAction={(id) => onOpen(String(id))}
      >
        <MenuSection title={t('crew.task.recent')}>
          {recents.map((one) => {
            const member = context.memberOf(one.member);
            return (
              <MenuItem
                key={one.id}
                id={one.id}
                textValue={one.title}
                icon={member && <MemberAvatar project={project.id} member={member} size={20} />}
                detail={taskLine(one, context, t).text}
              >
                {one.title}
              </MenuItem>
            );
          })}
        </MenuSection>
      </Menu>
    </MenuTrigger>
  );
}

function MoreMenu({ task }: { task: CrewTask }) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const { branch, worktree } = task;
  if (!branch && !worktree) return null;
  return (
    <MenuTrigger>
      <IconButton label={t('crew.task.more')} icon={<Ellipsis />} size="small" />
      <Menu
        aria-label={t('crew.task.more')}
        placement="bottom end"
        onAction={(action) => {
          if (action === 'branch' && branch) {
            void host.copyText(branch).then(() => announce(t('crew.task.branchCopied')));
          }
          if (action === 'folder' && worktree) {
            void host.revealInFinder(worktree).catch((error: unknown) => showError(error));
          }
        }}
      >
        {branch && (
          <MenuItem id="branch" detail={branch}>
            {t('crew.task.copyBranch')}
          </MenuItem>
        )}
        {worktree && <MenuItem id="folder">{t('crew.task.openFolder')}</MenuItem>}
      </Menu>
    </MenuTrigger>
  );
}

function ActionRow({
  project,
  task,
  actions,
}: {
  project: CrewProject;
  task: CrewTask;
  actions: TaskActions;
}) {
  const { t } = useTranslation();
  const offers = offersOf(task);
  const [isDiscarding, setIsDiscarding] = useState(false);
  if (task.state === 'closed') return null;
  return (
    <div className={styles.actions} role="toolbar" aria-label={t('crew.task.actions')}>
      {offers.canMerge && (
        <TalkButton
          variant="primary"
          size="small"
          icon={<GitMerge size={14} strokeWidth={2} aria-hidden="true" />}
          isPending={actions.isMerging}
          onPress={actions.merge}
        >
          {t(hasWorkToMerge(task) ? 'crew.task.merge' : 'crew.task.accept')}
        </TalkButton>
      )}
      {offers.canGoOn && (
        <TalkButton
          variant="primary"
          size="small"
          icon={<Play size={12} fill="currentColor" strokeWidth={0} aria-hidden="true" />}
          isPending={actions.isGoingOn}
          onPress={actions.goOn}
        >
          {t('crew.task.goOn')}
        </TalkButton>
      )}
      {offers.canStop && (
        <TalkButton
          size="small"
          icon={<Square size={10} fill="currentColor" strokeWidth={0} aria-hidden="true" />}
          isPending={actions.isStopping}
          onPress={actions.stop}
        >
          {t('crew.task.stop')}
        </TalkButton>
      )}
      <MoveMenu project={project} task={task} actions={actions} />
      {offers.canClose && (
        <MenuTrigger>
          <TalkButton size="small">
            {t('crew.task.close')}
            <ChevronDown size={13} strokeWidth={2} aria-hidden="true" />
          </TalkButton>
          <Menu
            aria-label={t('crew.task.close')}
            placement="bottom start"
            onAction={(how) => {
              if (how === 'discarded') setIsDiscarding(true);
              else if (how === 'accepted' || how === 'kept') actions.close(how);
            }}
          >
            <MenuItem id="accepted" detail={t('crew.close.acceptedHint')}>
              {t('crew.close.accepted')}
            </MenuItem>
            <MenuItem id="kept" detail={t('crew.close.keptHint')}>
              {t('crew.close.kept')}
            </MenuItem>
            <MenuSeparator />
            <MenuItem id="discarded" isDestructive detail={t('crew.close.discardedHint')}>
              {t('crew.close.discarded')}
            </MenuItem>
          </Menu>
        </MenuTrigger>
      )}
      <AlertDialog
        isOpen={isDiscarding}
        onOpenChange={setIsDiscarding}
        tone="danger"
        title={t('crew.close.confirmTitle', { title: task.title })}
        actions={(close) => (
          <>
            <Button onPress={close} autoFocus>
              {t('common.cancel')}
            </Button>
            <Button
              variant="destructive"
              onPress={() => {
                close();
                actions.close('discarded');
              }}
            >
              {t('crew.close.discarded')}
            </Button>
          </>
        )}
      >
        {t('crew.close.confirmBody')}
      </AlertDialog>
    </div>
  );
}

/** Everyone else who could take it, with how each stands and what room it has. */
function MoveMenu({
  project,
  task,
  actions,
}: {
  project: CrewProject;
  task: CrewTask;
  actions: TaskActions;
}) {
  const { t } = useTranslation();
  const standing = useMemberStanding(project);
  const others = project.members.filter(
    (member) => member.isLead !== true && member.id !== task.member,
  );
  if (others.length === 0) return null;
  return (
    <MenuTrigger>
      <TalkButton
        size="small"
        icon={<ArrowLeftRight size={13} strokeWidth={2} aria-hidden="true" />}
      >
        {t('crew.task.move')}
      </TalkButton>
      <Menu
        aria-label={t('crew.task.move')}
        placement="bottom start"
        onAction={(id) => {
          const member = others.find((one) => one.id === id);
          if (member) actions.move(member.id, member.name);
        }}
      >
        {others.map((member) => {
          return (
            <MenuItem
              key={member.id}
              id={member.id}
              textValue={member.name}
              icon={<MemberAvatar project={project.id} member={member} size={20} />}
              detail={`${member.workerName} · ${standing(member)}`}
            >
              {member.name}
            </MenuItem>
          );
        })}
      </Menu>
    </MenuTrigger>
  );
}
