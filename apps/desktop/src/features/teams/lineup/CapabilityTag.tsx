import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import type { SeatProfile } from '../dispatch/defaults';
import { CostDots, CustomMark, EngineMark } from '../dispatch/Marks';
import { kindList, kindName } from '../dispatch/words';
import styles from './CapabilityTag.module.css';

/** How many strengths a card names; the rest are counted. */
const SHOWN = 2;

/** The tag as a screen reader hears it, at the end of the card's name. */
export function tagWords(profile: SeatProfile, t: TFunction): string {
  const engine = t(`teamsDispatch.engine.${profile.engine}`);
  const cost = t(`teamsDispatch.costLong.${profile.cost}`);
  const words =
    profile.strengths.length > 0
      ? t('teamsDispatch.seat.tag', { engine, kinds: kindList(profile.strengths, t), cost })
      : t('teamsDispatch.seat.tagNone', { engine, cost });
  return profile.isCustom
    ? `${words}${t('teamsDispatch.reason.join')}${t('teamsDispatch.seat.custom')}`
    : words;
}

/**
 * A member's card's capability line: its AI's icon, what it is best at (the first two), its cost
 * as dots, and a dot when the person changed them. Decorative: the card's name carries it.
 */
export function CapabilityTag({ profile }: { profile: SeatProfile }) {
  const { t } = useTranslation();
  const shown = profile.strengths.slice(0, SHOWN);
  const more = profile.strengths.length - shown.length;
  return (
    <span className={styles.tag} aria-hidden="true">
      <EngineMark engine={profile.engine} className={styles.engine} />
      <span className={styles.kinds} data-none={shown.length === 0 || undefined} data-fits="">
        {shown.length > 0
          ? shown.map((kind) => kindName(kind, t)).join(' · ')
          : t(`teamsDispatch.class.${profile.class}`)}
      </span>
      {more > 0 && (
        <span className={styles.more}>{t('teamsDispatch.seat.more', { count: more })}</span>
      )}
      {profile.isCustom && <CustomMark />}
      <span className={styles.spacer} />
      <CostDots cost={profile.cost} />
    </span>
  );
}
