import { useId, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewLineups, useCrewProjects } from '@/ipc/crewQueries';
import type { CrewLineup } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Button } from '@/ui/Button';
import { AntigravityNote } from '../people/AntigravityNote';
import { MemberAvatar } from '../people/MemberAvatar';
import { existingOf } from './draft';
import { LineupCard } from './LineupCard';
import styles from './LineupPin.module.css';
import { avatarOf } from './LineupRow';
import { revealLineup } from './reveal';
import { useLineupStore } from './store';
import { useLineupDecision } from './useLineupDecision';

const SHOWN = 4;

/** The goal's lineup that waits for the person, the newest. */
export function pendingLineupOf(
  lineups: readonly CrewLineup[] | undefined,
  goal: string,
): CrewLineup | undefined {
  return (lineups ?? [])
    .filter((each) => each.goal === goal && each.state === 'pending')
    .toSorted((a, b) => b.createdAt.localeCompare(a.createdAt))[0];
}

function PinBody({ lineup }: { lineup: CrewLineup }) {
  const { t } = useTranslation();
  const decision = useLineupDecision(lineup);
  const { data: projects } = useCrewProjects();
  const members = projects?.find((each) => each.id === lineup.project)?.members ?? [];
  const [isOpen, setOpen] = useState(false);
  const cardId = useId();
  const { cards } = decision.draft;
  const proposed = cards.map(({ member }) => member.worker);
  // 查看 brings the conversation's card into view; one the conversation does not show opens here.
  const show = () => {
    if (isOpen || !revealLineup(lineup.id)) setOpen(!isOpen);
  };
  return (
    <section className={styles.pin} aria-label={t('crewLineup.lineup.title')}>
      <div className={styles.bar}>
        <span className={styles.faces} aria-hidden="true">
          {cards.slice(0, SHOWN).map((card) => (
            <MemberAvatar
              key={card.key}
              project={lineup.project}
              member={{
                id: existingOf(card, members)?.id ?? card.key,
                avatar: avatarOf(card, existingOf(card, members)),
              }}
              size={22}
            />
          ))}
          {cards.length > SHOWN && <span className={styles.more}>+{cards.length - SHOWN}</span>}
        </span>
        <span className={styles.intro} title={lineup.intro}>
          {lineup.intro}
        </span>
        <Button
          variant="plain"
          size="small"
          aria-expanded={isOpen}
          aria-controls={cardId}
          onPress={show}
        >
          {t('crewLineup.lineup.show')}
        </Button>
        <Button
          variant="primary"
          size="small"
          isPending={decision.isApplying}
          isDisabled={decision.isDismissing || cards.length === 0}
          onPress={decision.apply}
        >
          {t('crewLineup.lineup.apply')}
        </Button>
      </div>
      <AntigravityNote offered={proposed} chosen={proposed} className={styles.note} />
      <div id={cardId}>
        <Collapse isOpen={isOpen}>
          <div className={styles.card}>
            <LineupCard lineup={lineup} isPinned />
          </div>
        </Collapse>
      </div>
    </section>
  );
}

/**
 * The goal's lineup that waits, pinned above the box while its card is out of view: its members
 * and sentence, 查看 and 套用. It goes once the card shows or the lineup is decided.
 */
export function LineupPin({ project, goal }: { project: string; goal: string }) {
  const { data: lineups } = useCrewLineups(project);
  const pending = pendingLineupOf(lineups, goal);
  const isCardInView = useLineupStore((state) =>
    pending ? state.inView[pending.id] === true : false,
  );
  const shown = pending && !isCardInView ? pending : undefined;
  return (
    <Collapse isOpen={shown !== undefined}>
      {shown && <PinBody key={shown.id} lineup={shown} />}
    </Collapse>
  );
}
