import './teamsTheme.css';
import '@/features/claudeChat/chatTheme.css';
import { useSearch } from '@tanstack/react-router';
import { Users } from 'lucide-react';
import { type ReactNode, useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useShortcuts } from '@/app/shortcuts';
import { setBoardOpen } from '@/features/team/attention/seen';
import { useTeams } from '@/ipc/teamsQueries';
import type { Team } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { ChatTab } from './chat/ChatTab';
import { LeadTerminalSheet } from './chat/LeadTerminalSheet';
import { NewTeamSheet } from './header/NewTeamSheet';
import { TeamHeader } from './header/TeamHeader';
import { LoadProblem } from './LoadProblem';
import { LineupTab } from './lineup/LineupTab';
import { ModeStage } from './ModeStage';
import { LiveSheet } from './members/LiveSheet';
import { TaskTeam } from './pageFollowers';
import { placeOf, rememberPlace } from './placeMemory';
import styles from './TeamsPage.module.css';
import { TeamsSkeleton } from './TeamsSkeleton';
import { TaskSheet } from './task/TaskSheet';
import { TasksTab } from './tasks/TasksTab';
import { TeamFileSheet } from './teamfile/TeamFileSheet';
import { modeShortcut, newGoalShortcut } from './teamsKeys';
import { parseTeamsSearch, TEAMS_TABS, type TeamsSearch, type TeamsTab } from './teamsSearch';
import { useCloseSheet, useTeamsNav } from './useTeamsNav';

/** The last value `value` had, kept while it is gone so a closing sheet still has its content. */
function useLastShown<T>(value: T | undefined): T | undefined {
  const last = useRef(value);
  if (value !== undefined) last.current = value;
  return last.current;
}

/** The team the person last looked at, for as long as the app runs. */
let lastTeam: string | null = null;

function pickTeam(teams: readonly Team[], wanted: string | undefined): Team | undefined {
  return (
    teams.find((team) => team.id === wanted) ??
    teams.find((team) => team.id === lastTeam) ??
    teams[0]
  );
}

/** Whether a popover or menu is open over the page (a tooltip does not count). */
function isOverlayOpen(): boolean {
  return document.querySelector('[data-placement]:not([role="tooltip"])') !== null;
}

/**
 * The address as the page shows it: one that names no mode (the sidebar's, a team picked) opens
 * the mode and task view the person left this team in.
 */
function withPlace(search: TeamsSearch, raw: Record<string, unknown>, team: Team | undefined) {
  if (!team || raw.tab !== undefined) return search;
  const place = placeOf(team.id);
  const view = search.view ?? place?.view;
  if (!place?.tab || (place.tab === search.tab && view === search.view)) return search;
  return { ...search, tab: place.tab, view };
}

/**
 * 協作 (v3「泳道」): one team at a time, in three modes: 對話 with 監工 and the team at work
 * beside it, 陣容 of its roles and members, and 任務 on the board or the map. The team file, a
 * member's live view and a task open as sheets over whichever mode shows.
 */
export function TeamsPage() {
  const { t } = useTranslation();
  const raw = useSearch({ strict: false }) as Record<string, unknown>;
  const parsed: TeamsSearch = parseTeamsSearch(raw);
  const go = useTeamsNav();
  const panel = useId();
  const { data: teams, isPending, error, refetch } = useTeams();
  const [isCreating, setIsCreating] = useState(false);
  const team = teams ? pickTeam(teams, parsed.team) : undefined;
  const search = withPlace(parsed, raw, team);
  const isPlaceFromMemory = search !== parsed;
  const closeSheet = useCloseSheet();
  const shownWho = useLastShown(search.who);
  const shownJob = useLastShown(search.job);
  const shownTerminal = useLastShown(search.terminal);

  useEffect(() => {
    if (team) lastTeam = team.id;
  }, [team]);
  // The address catches up with a remembered place, so what opens next keeps the mode.
  useEffect(() => {
    if (isPlaceFromMemory) go({ tab: search.tab, ...(search.view ? { view: search.view } : {}) });
  }, [isPlaceFromMemory, search.tab, search.view, go]);
  useEffect(() => {
    if (team && !isPlaceFromMemory) {
      rememberPlace(team.id, { tab: search.tab, ...(search.view ? { view: search.view } : {}) });
    }
  }, [team, isPlaceFromMemory, search.tab, search.view]);

  const newGoal = newGoalShortcut();
  // A mode reached by its keys takes the keyboard to its tab: what had the focus went with the
  // mode it was in.
  const focusTab = useRef<TeamsTab | null>(null);
  useEffect(() => {
    if (focusTab.current !== search.tab) return;
    focusTab.current = null;
    document
      .querySelector<HTMLElement>(`[role="tab"][data-tab="${search.tab}"]`)
      ?.focus({ preventScroll: true });
  }, [search.tab]);
  useShortcuts(
    team
      ? [
          ...TEAMS_TABS.map((tab) => ({
            shortcut: modeShortcut(tab),
            run: () => {
              // An open popover or menu belongs to this mode: the keys wait until it closes.
              if (isOverlayOpen()) return;
              focusTab.current = tab === search.tab ? null : tab;
              go({ tab, section: undefined });
            },
          })),
          ...(newGoal
            ? [
                {
                  shortcut: newGoal,
                  run: () => {
                    if (!isOverlayOpen()) go({ tab: 'chat', goal: 'new' }, { push: true });
                  },
                },
              ]
            : []),
        ]
      : [],
  );
  // The page is where tasks are seen: how each ended counts as seen while the board shows it.
  useEffect(() => {
    setBoardOpen(true);
    return () => setBoardOpen(false);
  }, []);

  const sheet = (
    <NewTeamSheet
      isOpen={isCreating}
      onOpenChange={setIsCreating}
      onCreated={(made) => go({ team: made.id, tab: 'lineup', section: undefined }, { push: true })}
    />
  );

  if (!teams && error) {
    return (
      <div className={styles.page}>
        <header className={styles.emptyHeader} data-tauri-drag-region>
          <h1 className={styles.emptyTitle} tabIndex={-1} data-page-title>
            {t('teams.page.title')}
          </h1>
        </header>
        <LoadProblem error={error} title={t('teams.loadFailed')} onRetry={() => void refetch()} />
      </div>
    );
  }
  if (isPending || !teams) {
    return (
      <div className={styles.page}>
        <TeamsSkeleton tab={search.tab} label={t('teams.loading')} />
      </div>
    );
  }
  if (!team) {
    return (
      <div className={styles.page}>
        <header className={styles.emptyHeader} data-tauri-drag-region>
          <h1 className={styles.emptyTitle} tabIndex={-1} data-page-title>
            {t('teams.page.title')}
          </h1>
        </header>
        <div className={styles.center}>
          <EmptyState
            icon={<Users />}
            title={t('teams.empty.title')}
            description={t('teams.empty.body')}
            actions={
              <Button variant="primary" onPress={() => setIsCreating(true)}>
                {t('teams.empty.action')}
              </Button>
            }
          />
        </div>
        {sheet}
      </div>
    );
  }

  // Another team opens where the person left it.
  const switchTeam = (id: string) => {
    const place = placeOf(id);
    go({
      team: id,
      goal: undefined,
      job: undefined,
      who: undefined,
      role: undefined,
      ...(place?.tab ? { tab: place.tab, view: place.view } : {}),
    });
  };
  let body: ReactNode;
  switch (search.tab) {
    case 'chat':
      body = <ChatTab team={team} goal={search.goal} conversation={search.conversation} />;
      break;
    case 'lineup':
      body = <LineupTab team={team} />;
      break;
    case 'tasks':
      body = <TasksTab team={team} view={search.view ?? 'board'} only={search.only} />;
      break;
  }

  return (
    <div className={styles.page} data-tab={search.tab}>
      <TaskTeam job={search.job} team={team.id} />
      <TeamHeader
        team={team}
        teams={teams}
        tab={search.tab}
        panel={panel}
        isFileOpen={search.file !== undefined}
        onTab={(tab) => go({ tab, section: undefined })}
        onSwitch={switchTeam}
        onNewTeam={() => setIsCreating(true)}
        onFile={() =>
          search.file
            ? closeSheet({ file: undefined, section: undefined })
            : go({ file: 'rules' }, { push: true })
        }
      />
      <ModeStage
        stageKey={`${team.id}-${search.tab}`}
        team={team.id}
        index={TEAMS_TABS.indexOf(search.tab)}
        panel={panel}
        label={t(`teams.modes.${search.tab}`)}
      >
        {body}
      </ModeStage>
      <TeamFileSheet
        team={team}
        section={search.file}
        isOpen={search.file !== undefined}
        // Closing also drops the old settings section a saved link may have opened it with.
        onOpenChange={(open) => {
          if (!open) closeSheet({ file: undefined, section: undefined });
        }}
      />
      {shownWho && (
        <LiveSheet
          key={shownWho}
          team={team}
          who={shownWho}
          isOpen={search.who !== undefined}
          onClose={() => closeSheet({ who: undefined })}
        />
      )}
      {shownTerminal && (
        <LeadTerminalSheet
          key={shownTerminal}
          team={team}
          goal={shownTerminal}
          isOpen={search.terminal !== undefined}
          onClose={() => closeSheet({ terminal: undefined })}
        />
      )}
      {shownJob && (
        <TaskSheet
          key={shownJob}
          team={team}
          job={shownJob}
          isOpen={search.job !== undefined}
          onClose={() => closeSheet({ job: undefined })}
        />
      )}
      {sheet}
    </div>
  );
}
