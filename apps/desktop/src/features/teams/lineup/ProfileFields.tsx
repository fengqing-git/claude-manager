import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { TeamMember, TeamWorkerProfile } from '@/ipc/types';
import { CostPicker } from '../dispatch/CostPicker';
import { CLASS_DEFAULTS, type SeatProfile } from '../dispatch/defaults';
import { KindPicker } from '../dispatch/KindPicker';
import { useProfileChange } from '../dispatch/useDispatchChanges';
import styles from './MemberPopover.module.css';

/**
 * A member's 擅長 and 成本 in its popover: what the scheduler scores it by in this role, which the
 * person may set for it everywhere (`teams.setProfile`), and the way back to the default. A
 * daemon older than dispatch keeps no such setting: the defaults show, not to be changed.
 */
export function ProfileFields({
  member,
  stored,
  seat,
}: {
  member: Pick<TeamMember, 'worker' | 'name'>;
  /** As `teams.profiles` lists it; none from an older daemon. */
  stored: TeamWorkerProfile | undefined;
  /** What it is scored by in this role. */
  seat: SeatProfile;
}) {
  const { t } = useTranslation();
  const change = useProfileChange();
  const custom = stored?.custom;
  const isReadOnly = stored === undefined;
  const className = t(`teamsDispatch.class.${seat.class}`);
  return (
    <>
      <section className={styles.field}>
        <div className={styles.fieldHead}>
          <span className={styles.fieldLabel}>{t('teamsDispatch.profile.strengths')}</span>
          {custom?.strengths ? (
            <Button
              className={styles.link}
              onPress={() => void change(member.worker, { strengths: null })}
            >
              {t('teamsDispatch.profile.reset')}
            </Button>
          ) : (
            <span className={styles.aside}>
              {t('teamsDispatch.profile.defaultFrom', { class: className })}
            </span>
          )}
        </div>
        <KindPicker
          label={t('teamsDispatch.profile.strengthsOf', { name: member.name })}
          value={seat.strengths}
          isDisabled={isReadOnly}
          onChange={(strengths) => void change(member.worker, { strengths })}
        />
      </section>
      <section className={styles.field}>
        <div className={styles.fieldHead}>
          <span className={styles.fieldLabel}>{t('teamsDispatch.profile.cost')}</span>
          {custom?.cost ? (
            <Button
              className={styles.link}
              onPress={() => void change(member.worker, { cost: null })}
            >
              {t('teamsDispatch.profile.reset')}
            </Button>
          ) : (
            <span className={styles.aside}>{t('teamsDispatch.profile.costHint')}</span>
          )}
        </div>
        <CostPicker
          label={t('teamsDispatch.profile.costOf', { name: member.name })}
          value={custom?.cost ?? null}
          followed={CLASS_DEFAULTS[seat.class].cost}
          isDisabled={isReadOnly}
          onChange={(cost) => void change(member.worker, { cost })}
        />
        <p className={styles.hint}>{t('teamsDispatch.profile.shared')}</p>
      </section>
    </>
  );
}
