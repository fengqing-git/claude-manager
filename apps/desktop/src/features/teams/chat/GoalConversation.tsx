import { Ellipsis, Folder } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { TeamCardsScope } from '@/features/claudeChat/team/teamCardsScope';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamGoalMatrices, useTeamWorkers } from '@/ipc/teamsQueries';
import type { Team, TeamGoal } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import { Menu, MenuItem } from '@/ui/Menu';
import { useOpenCards } from '../dispatch/useOpenCards';
import { IntegrationPanel } from '../integration/IntegrationPanel';
import { MatrixEditor } from '../learning/MatrixEditor';
import { useOpenGoal, useUpdateGoal } from '../useTeamsMutations';
import { useTeamsNav } from '../useTeamsNav';
import { useWhen } from '../words';
import styles from './Conversation.module.css';
import { GoalWaitPanel } from './GoalWaitPanel';
import { goalEntry } from './goalGroups';
import { folderName, type GoalWait, goalWaitOf } from './goalWait';
import { LeadComposer } from './LeadComposer';
import { LeadTranscript } from './LeadTranscript';
import { LeadWaits } from './LeadWaits';
import { useLeadChat } from './leadChat';
import { leadRoleOf } from './leadLine';
import { type LeadReadiness, useLeadReadiness } from './queueModel';

type TalkState = 'running' | 'starting' | 'waiting' | 'idle' | 'done';

const CHIP: Readonly<Record<TalkState, string>> = {
  running: 'run',
  starting: 'run',
  waiting: 'rest',
  idle: 'idle',
  done: 'done',
};

/**
 * Who runs the goal now and who would take over, beside its state in the header: each part whole
 * or not at all, so a narrow head drops the backup before it cuts a name or a state in half.
 */
function useLeadLine(
  team: Team,
  goal: TeamGoal,
  wait: GoalWait | null,
  readiness: LeadReadiness,
): string[] {
  const { t } = useTranslation();
  const when = useWhen();
  const members = leadRoleOf(team)?.members ?? [];
  const leadKey = goal.lead ? JSON.stringify(goal.lead.worker) : null;
  const backup = members.find((member) => JSON.stringify(member.worker) !== leadKey);
  const tail = backup ? [t('teams.lead.backup', { name: backup.name })] : [];
  if (wait) {
    switch (wait.kind) {
      case 'engine':
        return [t('teams.lead.enginePaused')];
      case 'folder':
        return [
          t('teams.lead.folderNotShared', { name: wait.lead?.name ?? t('teams.composer.lead') }),
        ];
      case 'notReady':
        return [t('teams.lead.notReady', { name: wait.lead?.name ?? t('teams.composer.lead') })];
      case 'held':
        return [t('teams.lead.held', { name: wait.lead.name })];
      case 'until':
        return [
          t('teams.lead.waitingForNoTime', { name: wait.lead.name }),
          t('teams.lead.expected', { time: when.clock(wait.until) }),
        ];
      case 'member':
        return [t('teams.lead.waitingForNoTime', { name: wait.lead.name })];
      case 'nobody':
        return [t('teams.lead.nobody')];
    }
  }
  const name = goal.lead?.name ?? '';
  if (goal.state === 'idle') {
    return [name ? t('teams.lead.idle', { name }) : t('teams.lead.idleNobody'), ...tail];
  }
  // The daemon calls a goal running once its lead's conversation was launched; until Claude Code
  // there took it up, every message waits, so the line says it is still starting.
  if (readiness === 'starting') return [t('teams.lead.startingCli', { name }), ...tail];
  if (goal.state === 'starting') return [t('teams.lead.starting', { name }), ...tail];
  return [t('teams.lead.running', { name }), ...tail];
}

/**
 * One goal's main conversation: its title and state, the conversation with 監工 as the chat keeps
 * it, and the box to talk to 監工. An idle goal is taken up again on its lead as it opens.
 */
export function GoalConversation({ team, goal }: { team: Team; goal: TeamGoal }) {
  const { t } = useTranslation();
  const chatKey = useLeadChat(goal.id, goal.chat, goal.state);
  const open = useOpenGoal();
  const go = useTeamsNav();
  const update = useUpdateGoal();
  const showError = useErrorToast();
  const { data: workers } = useTeamWorkers();
  const { data: jobs } = useTeamJobs();
  const wait = goalWaitOf(goal, team, workers);
  const readiness = useLeadReadiness(chatKey);
  const line = useLeadLine(team, goal, wait, readiness);
  const openCards = useOpenCards(team.id);
  const opened = useRef<string | null>(null);
  const { data: matrices } = useTeamGoalMatrices(team.id);
  // A daemon from before matrices answers null: the goal's menu offers none.
  const hasMatrices = Array.isArray(matrices);
  const [isEditingMatrix, setEditingMatrix] = useState(false);

  useEffect(() => {
    if (goal.state !== 'idle' || opened.current === goal.id) return;
    opened.current = goal.id;
    open.mutate({ goal: goal.id }, { onError: (error) => showError(error) });
  }, [goal.id, goal.state, open, showError]);

  const group = goalEntry(goal, jobs ?? [], openCards).group;
  const state: TalkState =
    goal.state === 'waiting_lead' || group === 'waiting'
      ? 'waiting'
      : group === 'done'
        ? 'done'
        : goal.state === 'idle'
          ? 'idle'
          : goal.state === 'starting' || readiness === 'starting'
            ? 'starting'
            : 'running';
  const folder = goal.folder ?? team.folders[0];
  // What opens the box again: the server, the person's retry or resume, else the lead itself.
  const closedHint =
    wait?.kind === 'engine'
      ? t('teams.composer.enginePaused')
      : wait?.kind === 'folder' || wait?.kind === 'notReady'
        ? t('teams.composer.afterRetry')
        : wait?.kind === 'held'
          ? t('teams.composer.afterResume', { name: wait.lead.name })
          : goal.state === 'waiting_lead'
            ? t('teams.composer.waiting')
            : t('teams.composer.opening');
  return (
    <section
      className={styles.panel}
      aria-label={t('teams.lead.panelLabel', { title: goal.title })}
    >
      <div className={styles.head}>
        <h2 className={styles.title}>{goal.title || t('teams.goals.untitled')}</h2>
        <span className={styles.state} data-tone={CHIP[state]}>
          {t(`teams.talk.state.${state}`)}
        </span>
        <span className={styles.leadLine} title={line.join(' · ')}>
          {line.map((part) => (
            <span key={part} className={styles.leadPart}>
              {part}
            </span>
          ))}
        </span>
        {folder && (
          <button
            type="button"
            className={styles.folder}
            title={folder}
            aria-label={t('teams.talk.folder', { name: folderName(folder) })}
            onClick={() => go({ file: 'folders' }, { push: true })}
          >
            <Folder size={14} strokeWidth={1.7} aria-hidden="true" />
            <span className={styles.folderName}>{folderName(folder)}</span>
          </button>
        )}
        <MenuTrigger>
          <IconButton
            label={t('teams.goals.more')}
            icon={<Ellipsis />}
            size="small"
            className={styles.more}
          />
          <Menu
            aria-label={t('teams.talk.more')}
            placement="bottom end"
            onAction={(action) => {
              if (action === 'matrix') setEditingMatrix(true);
              if (action === 'archive') {
                update.mutate(
                  { goal: goal.id, isArchived: true },
                  // An archived goal leaves the column: the page moves on to the next one.
                  {
                    onSuccess: () => go({ goal: undefined }),
                    onError: (error) => showError(error),
                  },
                );
              }
            }}
          >
            {hasMatrices && <MenuItem id="matrix">{t('teamsLearning.matrix.menu')}</MenuItem>}
            <MenuItem id="archive">{t('teams.goals.archive')}</MenuItem>
          </Menu>
        </MenuTrigger>
      </div>
      <IntegrationPanel team={team} goal={goal} onEditMatrix={() => setEditingMatrix(true)} />
      {hasMatrices && (
        <MatrixEditor
          team={team}
          goal={goal}
          isOpen={isEditingMatrix}
          onOpenChange={setEditingMatrix}
        />
      )}
      <div className={styles.conversation}>
        {goal.chat ? (
          <TeamCardsScope>
            <LeadTranscript
              chatKey={chatKey}
              team={team}
              goal={goal}
              label={t('teams.lead.transcriptLabel', { title: goal.title })}
            />
          </TeamCardsScope>
        ) : wait ? (
          <GoalWaitPanel goal={goal} wait={wait} />
        ) : (
          <p className={styles.quiet}>{closedHint}</p>
        )}
      </div>
      <div className={styles.composerSlot}>
        {goal.chat && <LeadWaits chatKey={chatKey} goal={goal} />}
        <LeadComposer
          team={team}
          target={{
            kind: 'chat',
            chatKey,
            lead: goal.lead ?? null,
            isOpen: goal.chat !== undefined && wait?.kind !== 'engine',
            closedHint,
          }}
        />
      </div>
    </section>
  );
}
