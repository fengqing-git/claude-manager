import type { CSSProperties, PointerEventHandler, Ref } from 'react';
import { useLayoutEffect, useRef, useState } from 'react';
import { Focusable } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { HostAgent, InstanceView, TeamMember } from '@/ipc/types';
import { Tooltip } from '@/ui/Tooltip';
import type { SeatProfile } from '../dispatch/defaults';
import { kindList } from '../dispatch/words';
import { CapabilityTag, tagWords } from './CapabilityTag';
import type { SeatState, Slots, WeeklyUse } from './lineupModel';
import styles from './SeatCard.module.css';
import { SeatFace } from './SeatFace';
import { EffortBars, SlotMarks } from './SeatMarks';
import { type ChoiceWords, choicesSentence, type SeatLine } from './seatWords';

export interface SeatLook {
  state: SeatState;
  line: SeatLine;
  words: ChoiceWords;
  level: number;
  slots: Slots;
  use: WeeklyUse | null;
  /** An agent's estimated usage left, in words. */
  estimate: string | null;
  /** What the scheduler scores it by in this role; 監工's members show none. */
  profile: SeatProfile;
  showsProfile: boolean;
}

/**
 * One member in its lane: its place in the hand-over order, its face ringed by how it stands,
 * what it does, its model, effort and concurrency, and its weekly usage as a thin underline.
 * Pressing it opens its settings; dragging it moves it in the order.
 */
export function SeatCard({
  ref,
  flipKey,
  member,
  position,
  look,
  instances,
  agents,
  isSelected,
  isLifted,
  offset,
  onOpen,
  onPointerDown,
}: {
  ref?: Ref<HTMLButtonElement>;
  /** Its key among the lane's moving parts. */
  flipKey?: string;
  member: TeamMember;
  position: number;
  look: SeatLook;
  instances: readonly InstanceView[] | undefined;
  agents: readonly HostAgent[] | undefined;
  isSelected: boolean;
  isLifted: boolean;
  /** Where a drag has carried it, relative to its place. */
  offset: { x: number; y: number } | null;
  onOpen: () => void;
  onPointerDown: PointerEventHandler<HTMLButtonElement>;
}) {
  const { t } = useTranslation();
  const { state, line, words, level, slots, use, estimate, profile, showsProfile } = look;
  const values = {
    name: member.name,
    position,
    state: line.full ?? (line.extra ? `${line.text} ${line.extra}` : line.text),
    choices: choicesSentence(t, words),
    running: slots.lit,
    total: slots.total,
  };
  const label = [
    use && !use.isEstimate
      ? t('teamsSettings.seat.labelUse', { ...values, percent: use.percent })
      : t('teamsSettings.seat.label', values),
    ...(estimate ? [estimate] : []),
    ...(showsProfile ? [tagWords(profile, t)] : []),
  ].join(t('teamsDispatch.reason.join'));
  const strengths = showsProfile ? kindList(profile.strengths, t) : '';
  /** The tag names two strengths; the rest are in the tooltip. */
  const hasMoreStrengths = showsProfile && profile.strengths.length > 2;
  const card = useRef<HTMLButtonElement>(null);
  const isCut = useIsCut(card, `${member.name}\n${line.text}\n${words.model}\n${strengths}`);
  const full = line.full ?? line.text;
  return (
    <Tooltip
      content={
        <span className={styles.tip}>
          <span className={styles.tipName}>{member.name}</span>
          <span>{line.extra ? `${full} ${line.extra}` : full}</span>
          <span>{values.choices}</span>
          {strengths && <span>{strengths}</span>}
        </span>
      }
      placement="top"
      // Only where the card had to leave something out, and never over its open settings.
      isDisabled={!(isCut || hasMoreStrengths) || isSelected || isLifted}
    >
      <Focusable>
        <button
          ref={(element) => {
            card.current = element;
            if (typeof ref === 'function') ref(element);
            else if (ref) (ref as { current: HTMLButtonElement | null }).current = element;
          }}
          type="button"
          className={styles.seat}
          data-seat=""
          data-flip={flipKey}
          data-selected={isSelected || undefined}
          data-dim={state === 'paused' || undefined}
          data-lifted={isLifted || undefined}
          style={
            offset
              ? ({ '--_dx': `${offset.x}px`, '--_dy': `${offset.y}px` } as CSSProperties)
              : undefined
          }
          aria-label={label}
          aria-haspopup="dialog"
          aria-expanded={isSelected}
          onClick={onOpen}
          onPointerDown={onPointerDown}
        >
          <span className={styles.order} aria-hidden="true">
            {position}
          </span>
          <span className={styles.top}>
            <SeatFace
              worker={member.worker}
              name={member.name}
              instances={instances}
              agents={agents}
              state={state}
            />
            <span className={styles.names}>
              <span className={styles.name} data-fits="">
                {member.name}
              </span>
              <span className={styles.sub} data-tone={line.tone}>
                <span className={styles.subText} data-fits="">
                  {line.text}
                </span>
                {line.extra && <span className={styles.subExtra}>{line.extra}</span>}
              </span>
            </span>
          </span>
          <span className={styles.row} aria-hidden="true">
            <span
              className={styles.model}
              data-inherited={words.modelIsOwn ? undefined : ''}
              data-fits=""
            >
              {words.model}
            </span>
            {words.effort && (
              <>
                <EffortBars level={level} isOwn={words.effortIsOwn} />
                <span className={styles.effort} data-inherited={words.effortIsOwn ? undefined : ''}>
                  {words.effort}
                </span>
              </>
            )}
            <span className={styles.spacer} />
            <SlotMarks slots={slots} />
          </span>
          {showsProfile && <CapabilityTag profile={profile} />}
          {use && (
            <span
              className={styles.use}
              data-high={use.isHigh || undefined}
              data-estimate={use.isEstimate || undefined}
              aria-hidden="true"
            >
              <i style={{ width: `${Math.max(2, use.percent)}%` }} />
            </span>
          )}
        </button>
      </Focusable>
    </Tooltip>
  );
}

/** Whether a line under `box` is cut short now, looked at again when its words change. */
function useIsCut(box: React.RefObject<HTMLElement | null>, words: string): boolean {
  const [isCut, setCut] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: the words are what can change the fit.
  useLayoutEffect(() => {
    const element = box.current;
    if (!element) return;
    const parts = element.querySelectorAll<HTMLElement>('[data-fits]');
    setCut([...parts].some((part) => part.scrollWidth > part.clientWidth + 1));
  }, [box, words]);
  return isCut;
}
