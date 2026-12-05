import type { CrewGoal, CrewInboxItem, CrewTask } from '@/ipc/types';
import type { RowSetting } from '../RailTaskRow';

/** What every card of the tray takes from the rail. */
export interface CardSetting extends RowSetting {
  goalOf: (goal: string | undefined) => CrewGoal | undefined;
  /** Shows a goal's conversation. */
  onGoal: (goal: string) => void;
  onLineup: () => void;
}

export interface CardProps {
  item: CrewInboxItem;
  /** The item's task, as read now. */
  task: CrewTask | undefined;
  setting: CardSetting;
}
