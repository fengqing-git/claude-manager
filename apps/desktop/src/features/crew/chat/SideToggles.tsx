// The way to 對話's two sides from the ends of the conversation's head, over whatever the middle
// shows. Beside the conversation a side is hidden and shown as an account's conversation list is;
// in a narrow window its button opens it over the conversation. Each side has one of the two.
import { ListChecks, ListTree, X } from 'lucide-react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import {
  type PanelSignal,
  PanelSignalDot,
  PanelToggleButton,
} from '@/features/terminal/PanelToggleButton';
import { useFormat } from '@/lib/useFormat';
import { IconButton } from '@/ui/IconButton';
import { Tooltip } from '@/ui/Tooltip';
import styles from './SideToggles.module.css';
import type { TrayNews } from './trayNews';
import type { Sides } from './useSides';

/** How many things wait for the person, on the corner of the tasks' button: a ring as one comes. */
function Badge({ count, news }: { count: number; news: TrayNews }) {
  const format = useFormat();
  return (
    <span className={styles.badge} aria-hidden="true">
      {format.number(count)}
      {news.isUnseen && news.arrivals > 0 && <span key={news.arrivals} className={styles.ring} />}
    </span>
  );
}

export function GoalsToggle({
  sides,
  controls,
  signal,
}: {
  sides: Sides;
  controls: string;
  /** What the goals beside the open one ask for most. */
  signal: PanelSignal | null;
}) {
  const { t } = useTranslation();
  const state = sides.states.goals;
  const press = () => sides.press('goals');
  if (state === 'drawer') {
    const isOpen = sides.open === 'goals';
    return (
      <IconButton
        label={t('crew.goals.show')}
        icon={isOpen ? <X /> : <ListTree />}
        size="small"
        ref={sides.toggles.goals}
        className={styles.goalsDrawer}
        aria-expanded={isOpen}
        aria-controls={controls}
        onPress={press}
      />
    );
  }
  const isShown = state === 'column';
  const asks = isShown ? null : signal;
  return (
    <PanelToggleButton
      side="start"
      label={isShown ? t('crew.goals.hideList') : t('crew.goals.showList')}
      note={asks ? t(`crew.goals.others.${asks}`) : undefined}
      controls={controls}
      isShown={isShown}
      ref={sides.toggles.goals}
      className={styles.goals}
      onPress={press}
    >
      {asks && <PanelSignalDot signal={asks} />}
    </PanelToggleButton>
  );
}

export function TasksToggle({
  sides,
  controls,
  needsYou,
  news,
}: {
  sides: Sides;
  controls: string;
  /** Everything of the project that waits for the person. */
  needsYou: number;
  /** What of it came while the side was put away. */
  news: TrayNews;
}) {
  const { t } = useTranslation();
  const state = sides.states.panel;
  const press = () => sides.press('panel');
  const note = news.isUnseen ? t('crew.rail.news') : undefined;
  if (state === 'drawer') {
    const isOpen = sides.open === 'panel';
    const label =
      needsYou > 0 ? t('crew.rail.showWithCount', { count: needsYou }) : t('crew.rail.show');
    return (
      <Tooltip content={label}>
        <Button
          ref={sides.toggles.panel}
          className={styles.tasksDrawer}
          data-news={news.isUnseen || undefined}
          aria-label={note ? `${label}${t('common.listSeparator')}${note}` : label}
          aria-expanded={isOpen}
          aria-controls={controls}
          onPress={press}
        >
          <ListChecks size={16} strokeWidth={1.9} aria-hidden="true" />
          {needsYou > 0 && !isOpen && <Badge count={needsYou} news={news} />}
        </Button>
      </Tooltip>
    );
  }
  const isShown = state === 'column';
  const isAsking = !isShown && needsYou > 0;
  return (
    <PanelToggleButton
      side="end"
      label={
        isShown
          ? t('crew.rail.hideList')
          : isAsking
            ? t('crew.rail.showListWithCount', { count: needsYou })
            : t('crew.rail.showList')
      }
      note={note}
      controls={controls}
      isShown={isShown}
      ref={sides.toggles.panel}
      className={styles.tasks}
      data-news={news.isUnseen || undefined}
      onPress={press}
    >
      {isAsking && <Badge count={needsYou} news={news} />}
    </PanelToggleButton>
  );
}
