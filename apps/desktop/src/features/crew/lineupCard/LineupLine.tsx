import { ArrowRight, CircleCheck, CircleSlash, History } from 'lucide-react';
import type { Ref } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewLineup } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { MemberAvatar } from '../people/MemberAvatar';
import { draftOf } from './draft';
import styles from './LineupCard.module.css';
import { avatarOf } from './LineupRow';
import { revealLineup } from './reveal';

const ICONS = { applied: CircleCheck, dismissed: CircleSlash, superseded: History } as const;
const SHOWN = 5;

/**
 * A decided lineup as one quiet line: the members it brought, or that it was not taken; one a
 * newer lineup replaced is faint, with the way to the newer.
 */
export function LineupLine({
  ref,
  lineup,
  newer,
}: {
  ref?: Ref<HTMLDivElement>;
  lineup: CrewLineup;
  newer?: string;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  if (lineup.state === 'pending') return null;
  const Icon = ICONS[lineup.state];
  const cards =
    lineup.state === 'applied' && lineup.applied
      ? lineup.applied.map((member) => ({ member, key: member.name, reason: '', exists: false }))
      : draftOf(lineup).cards;
  const known = new Map(
    lineup.cards.map((card) => [card.member.name.toLowerCase(), card.member.avatar]),
  );
  const count = cards.length;
  const text =
    lineup.state === 'applied'
      ? t('crewLineup.lineup.appliedLine', { count })
      : t(`crewLineup.lineup.${lineup.state}`);
  return (
    <div ref={ref} tabIndex={-1} className={styles.line} data-state={lineup.state}>
      <Icon className={styles.lineIcon} aria-hidden="true" />
      <span className={styles.lineText}>{text}</span>
      {lineup.state === 'applied' && (
        <span className={styles.faces} aria-hidden="true">
          {cards.slice(0, SHOWN).map((card) => (
            <MemberAvatar
              key={card.key}
              project={lineup.project}
              member={{
                id: card.key,
                avatar: avatarOf(
                  {
                    ...card,
                    member: {
                      ...card.member,
                      avatar: card.member.avatar ?? known.get(card.member.name.toLowerCase()),
                    },
                  },
                  undefined,
                ),
              }}
              size={18}
            />
          ))}
        </span>
      )}
      {lineup.state === 'applied' && lineup.decidedBy === 'lead' && (
        <span className={styles.lineBy}>{t('crewLineup.lineup.byLead')}</span>
      )}
      <time className={styles.lineTime}>{format.clock(lineup.decidedAt ?? lineup.createdAt)}</time>
      {lineup.state === 'superseded' && newer && (
        <button type="button" className={styles.newer} onClick={() => revealLineup(newer)}>
          {t('crewLineup.lineup.newer')}
          <ArrowRight aria-hidden="true" />
        </button>
      )}
    </div>
  );
}
