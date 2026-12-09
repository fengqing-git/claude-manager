import { useTranslation } from 'react-i18next';
import type { CrewProject } from '@/ipc/types';
import { Collapse } from '@/lib/motion/Collapse';
import { Switch } from '@/ui/Switch';
import type { CrewEdits } from '../lineup/edits/useCrewEdits';
import { DEFAULT_OPEN_GOALS, MAX_OPEN_GOALS } from '../lineup/model/limits';
import { SeatsStepper } from '../lineup/SeatsStepper';
import { InfoTip } from '../ui/InfoTip';
import styles from './LeadGoalsSetting.module.css';

/**
 * 駕駛員可以開新目標, and while it may, how many goals may be open before it opens none: the
 * person's alone, as a daemon that says neither means on and twelve.
 */
export function LeadGoalsSetting({ project, edits }: { project: CrewProject; edits: CrewEdits }) {
  const { t } = useTranslation();
  const isOn = project.leadsOpenGoals ?? true;
  const most = project.maxOpenGoals ?? DEFAULT_OPEN_GOALS;
  const open = t('crewLineup.project.openGoals');
  return (
    <div className={styles.group}>
      <div className={styles.row}>
        <Switch
          isSelected={isOn}
          onChange={(leadsOpenGoals) => void edits.update({ leadsOpenGoals })}
          className={styles.switch}
        >
          {t('crewLineup.project.leadGoals')}
        </Switch>
        <InfoTip label={t('crewLineup.project.leadGoals')}>
          {t('crewLineup.project.leadGoalsAbout')}
        </InfoTip>
      </div>
      <Collapse isOpen={isOn}>
        <div className={styles.row} data-limit="">
          <span className={styles.name}>{open}</span>
          <SeatsStepper
            label={open}
            value={most}
            min={1}
            max={MAX_OPEN_GOALS}
            onChange={(maxOpenGoals) => void edits.update({ maxOpenGoals })}
          />
          <InfoTip label={open}>{t('crewLineup.project.openGoalsAbout')}</InfoTip>
        </div>
      </Collapse>
    </div>
  );
}
