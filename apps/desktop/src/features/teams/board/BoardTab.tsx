import { Check, ChevronDown } from 'lucide-react';
import { type KeyboardEvent, type ReactNode, useCallback, useMemo, useRef, useState } from 'react';
import { Button, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useTeamJobs } from '@/ipc/queries';
import { useTeamActivity, useTeamGoals, useTeamWorkers } from '@/ipc/teamsQueries';
import type { Team } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { Button as AppButton } from '@/ui/Button';
import { EmptyState } from '@/ui/EmptyState';
import { Menu, MenuItem, MenuSection } from '@/ui/Menu';
import { requestLeadFocus } from '../chat/focusLead';
import { useSummaryLine } from '../header/useSummaryLine';
import { LoadProblem } from '../LoadProblem';
import { shownGoals } from '../model/goals';
import { boardOf } from '../model/lanes';
import { mayMove } from '../motion/motion';
import { useArrivals } from '../motion/useArrivals';
import { useFlip } from '../motion/useFlip';
import { roleName } from '../roles/roleName';
import { useTeamsNav } from '../useTeamsNav';
import styles from './BoardTab.module.css';
import { cardAfter, isCardKey } from './boardKeys';
import { PARKED_LANE, ParkedLane } from './ParkedLane';
import { RoleLane } from './RoleLane';
import { useScrollEdges } from './scrollEdges';
import { previousWorkers } from './TaskCard';

const ALL = '__all__';

/** The lanes and cards a first load stands in for, in the shape the board will have. */
const SKELETON_LANES = [2, 3, 1] as const;

/** The cards the arrow keys can reach, lane by lane: none that are on their way out. */
function cardButtons(lanes: HTMLElement): HTMLElement[][] {
  return [...lanes.querySelectorAll<HTMLElement>('[data-flip]')].map((lane) =>
    [...lane.querySelectorAll<HTMLElement>('[data-card-open]')].filter(
      (button) => !button.closest('[data-exiting]'),
    ),
  );
}

function middleOf(button: HTMLElement): number {
  const rect = (button.closest('article') ?? button).getBoundingClientRect();
  return rect.top + rect.height / 2;
}

/**
 * 看板: a lane for each role at work, its members' places taken in its head, its tasks as cards
 * that follow the tasks live. A task opened shows its detail in the board's place.
 */
export function BoardTab({ team, only }: { team: Team; only: string | undefined }) {
  const { t } = useTranslation();
  const format = useFormat();
  const go = useTeamsNav();
  const now = useNow(60_000);
  const { data: jobs, error, refetch } = useTeamJobs();
  const { data: goals } = useTeamGoals(team.id);
  const { data: workers } = useTeamWorkers();
  const { data: activity } = useTeamActivity(team.id);
  const { summary } = useSummaryLine(team);
  const [onlyOpen, setOnlyOpen] = useState(false);
  const [showQuiet, setShowQuiet] = useState(false);
  const shown = shownGoals(goals);
  const filterGoal = only && shown.some((goal) => goal.id === only) ? only : null;
  const board = useMemo(
    () => boardOf(team, jobs ?? [], { goal: filterGoal, onlyOpen, showQuiet, now }),
    [team, jobs, filterGoal, onlyOpen, showQuiet, now],
  );
  const previous = useMemo(() => previousWorkers(activity?.entries), [activity?.entries]);
  const titles = useMemo(() => new Map((jobs ?? []).map((one) => [one.id, one.title])), [jobs]);
  const open = useCallback((id: string) => go({ job: id }, { push: true }), [go]);
  const tellLead = () => {
    go({ tab: 'chat' });
    requestLeadFocus();
  };

  if (!jobs && error) {
    return (
      <LoadProblem
        error={error}
        title={t('teams.board.loadFailed')}
        onRetry={() => void refetch()}
      />
    );
  }

  const goalTitle = shown.find((goal) => goal.id === filterGoal)?.title;
  const stats = [
    { id: 'running', value: summary.running, tone: 'live' },
    { id: 'review', value: summary.review, tone: 'ok' },
    { id: 'quotaWait', value: summary.quotaWait, tone: 'warn' },
    { id: 'doneToday', value: summary.doneToday },
    { id: 'handedOverToday', value: summary.handedOverToday },
  ] as const;

  return (
    <div className={styles.board}>
      <div className={styles.toolbar}>
        <dl className={styles.stats} aria-busy={!jobs || undefined}>
          {stats.map((stat) => (
            <div key={stat.id} className={styles.stat}>
              <dt className={styles.statLabel}>
                {'tone' in stat && (
                  <span className={styles.statDot} data-tone={stat.tone} aria-hidden="true" />
                )}
                {t(`teams.board.stats.${stat.id}`)}
              </dt>
              <dd className={styles.statValue}>
                {jobs ? (
                  format.number(stat.value)
                ) : (
                  <span className={styles.statWait} aria-hidden="true" />
                )}
              </dd>
            </div>
          ))}
        </dl>
        <div className={styles.filters}>
          <MenuTrigger>
            <Button className={styles.chip}>
              <span className={styles.chipText}>
                {goalTitle
                  ? t('teams.board.goalOne', { title: goalTitle })
                  : t('teams.board.goalAll')}
              </span>
              <ChevronDown size={13} aria-hidden="true" className={styles.chipChevron} />
            </Button>
            <Menu
              aria-label={t('teams.board.goalMenu')}
              onAction={(key) => go({ only: key === ALL ? undefined : String(key) })}
            >
              <MenuSection selectionMode="single" selectedKeys={[filterGoal ?? ALL]}>
                <MenuItem id={ALL}>{t('teams.board.goalEvery')}</MenuItem>
                {shown.map((goal) => (
                  <MenuItem key={goal.id} id={goal.id} textValue={goal.title}>
                    {goal.title}
                  </MenuItem>
                ))}
              </MenuSection>
            </Menu>
          </MenuTrigger>
          <button
            type="button"
            className={styles.chip}
            aria-pressed={onlyOpen}
            onClick={() => setOnlyOpen(!onlyOpen)}
          >
            {onlyOpen && <Check size={13} aria-hidden="true" className={styles.chipCheck} />}
            {t('teams.board.onlyOpen')}
          </button>
          {board.quiet.length > 0 && (
            <button
              type="button"
              className={styles.chip}
              data-quiet
              aria-pressed={showQuiet}
              onClick={() => setShowQuiet(!showQuiet)}
            >
              <span className={styles.chipText}>
                {t('teams.board.quiet', {
                  count: board.quiet.length,
                  names: format.list(board.quiet.map((role) => roleName(role, t))),
                })}
              </span>
            </button>
          )}
        </div>
      </div>
      {!jobs ? (
        <BoardSkeleton label={t('teams.board.loading')} />
      ) : board.lanes.length === 0 && board.parked.length === 0 ? (
        <div className={styles.empty}>
          <EmptyState
            title={t('teams.board.emptyTitle')}
            description={t('teams.board.emptyBody')}
            actions={
              <AppButton variant="primary" onPress={tellLead}>
                {t('teams.board.emptyAction')}
              </AppButton>
            }
          />
        </div>
      ) : (
        <LaneRow
          team={team.id}
          keys={[
            ...(board.parked.length > 0 ? [PARKED_LANE] : []),
            ...board.lanes.map((lane) => lane.role.id),
          ]}
        >
          {(isNew) => (
            <>
              {board.parked.length > 0 && (
                <ParkedLane
                  jobs={board.parked}
                  team={team}
                  previous={previous}
                  isNew={isNew(PARKED_LANE)}
                  onOpen={open}
                />
              )}
              {board.lanes.map((lane) => (
                <RoleLane
                  key={lane.role.id}
                  lane={lane}
                  team={team}
                  workers={workers}
                  previous={previous}
                  titles={titles}
                  isNew={isNew(lane.role.id)}
                  onOpen={open}
                />
              ))}
            </>
          )}
        </LaneRow>
      )}
    </div>
  );
}

/**
 * The lanes side by side: kept where they were scrolled, faded where they run on, walked with
 * the arrow keys. Lanes that join enter; the others glide aside to make room.
 */
function LaneRow({
  team,
  keys,
  children,
}: {
  team: string;
  keys: readonly string[];
  children: (isNew: (lane: string) => boolean) => ReactNode;
}) {
  const box = useRef<HTMLDivElement | null>(null);
  const edges = useScrollEdges('x', `${team}:board`);
  const ref = useCallback(
    (element: HTMLDivElement | null) => {
      box.current = element;
      return edges(element);
    },
    [edges],
  );
  const isNew = useArrivals(keys);
  useFlip(box, keys.join('\n'));
  const move = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!isCardKey(event.key) || event.metaKey || event.ctrlKey || event.altKey) return;
    const from = event.target as HTMLElement;
    if (!from.matches('[data-card-open]')) return;
    const columns = cardButtons(event.currentTarget);
    const lane = columns.findIndex((buttons) => buttons.includes(from));
    const index = columns[lane]?.indexOf(from) ?? -1;
    if (lane < 0 || index < 0) return;
    const next = cardAfter(
      columns.map((buttons) => buttons.map(middleOf)),
      { lane, index },
      event.key,
    );
    const target = next ? columns[next.lane]?.[next.index] : undefined;
    // At an edge the key still belongs to the board, so the page never scrolls instead.
    event.preventDefault();
    if (!target) return;
    target.focus({ preventScroll: true });
    (target.closest('li') ?? target).scrollIntoView({
      block: 'nearest',
      inline: 'nearest',
      behavior: mayMove() ? 'smooth' : 'auto',
    });
  };
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: the cards take the keys; this only moves the focus between them.
    <div ref={ref} className={styles.lanes} onKeyDown={move}>
      {children(isNew)}
    </div>
  );
}

/** Lanes of quiet cards while the tasks are read for the first time. */
function BoardSkeleton({ label }: { label: string }) {
  return (
    <div className={styles.lanes} role="status" aria-label={label} data-skeleton="">
      {SKELETON_LANES.map((cards, lane) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: placeholders never move.
        <div key={lane} className={styles.lane} aria-hidden="true">
          <div className={styles.laneHead}>
            <div className={styles.laneTitle}>
              <span className={styles.skelIcon} />
              <span className={styles.skelLine} style={{ width: '42%' }} />
            </div>
            <span className={styles.skelLine} data-quiet="" style={{ width: '58%' }} />
          </div>
          <div className={styles.cards}>
            {Array.from({ length: cards }, (_, card) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: placeholders never move.
              <div key={card} className={styles.skelCard}>
                <span className={styles.skelChip} />
                <span className={styles.skelLine} style={{ width: `${78 - card * 14}%` }} />
                <span className={styles.skelLine} data-quiet="" style={{ width: '52%' }} />
              </div>
            ))}
          </div>
        </div>
      ))}
    </div>
  );
}
