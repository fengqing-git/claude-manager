import { Radio, RadioGroup } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { TeamRoleRules, TeamRules } from '@/ipc/types';
import styles from './RoleRulesField.module.css';

type RuleKey = keyof TeamRoleRules;
type Choice = 'team' | 'on' | 'off';

const choiceOf = (value: boolean | undefined): Choice =>
  value === undefined ? 'team' : value ? 'on' : 'off';

/**
 * How this role hands its tasks over: each rule follows the team's (which it names) unless the
 * role sets its own. 監工's are always so, and say it.
 */
export function RoleRulesField({
  isLead,
  team,
  rules,
  onChange,
}: {
  isLead: boolean;
  team: TeamRules;
  rules: TeamRoleRules;
  onChange: (rules: TeamRoleRules) => void;
}) {
  const { t } = useTranslation();
  if (isLead) {
    return (
      <div className={styles.field}>
        <span className={styles.legend}>{t('teamsSettings.editor.rules.title')}</span>
        <p className={styles.fixed}>{t('teamsSettings.editor.rules.lead')}</p>
      </div>
    );
  }
  const row = (key: RuleKey, label: string, on: string, off: string) => {
    const teamWord = team[key] ? on : off;
    return (
      <RadioGroup
        className={styles.rule}
        value={choiceOf(rules[key])}
        onChange={(next) => {
          const { [key]: _old, ...rest } = rules;
          onChange(next === 'team' ? rest : { ...rest, [key]: next === 'on' });
        }}
        aria-label={label}
      >
        <span className={styles.ruleLabel} aria-hidden="true">
          {label}
        </span>
        <div className={styles.segments}>
          <Radio value="team" className={styles.segment}>
            {t('teamsSettings.editor.rules.followTeam', { value: teamWord })}
          </Radio>
          <Radio value="on" className={styles.segment}>
            {on}
          </Radio>
          <Radio value="off" className={styles.segment}>
            {off}
          </Radio>
        </div>
      </RadioGroup>
    );
  };
  return (
    <div className={styles.field}>
      <span className={styles.legend}>{t('teamsSettings.editor.rules.title')}</span>
      {row(
        'fiveHourSwitches',
        t('teamsSettings.editor.rules.fiveHour'),
        t('teamsSettings.file.rules.switchNow'),
        t('teamsSettings.file.rules.wait'),
      )}
      {row(
        'failuresSwitch',
        t('teamsSettings.editor.rules.failures', { count: team.failuresBeforeSwitch }),
        t('teamsSettings.file.rules.switchNext'),
        t('teamsSettings.file.rules.stay'),
      )}
      <p className={styles.hint}>{t('teamsSettings.editor.rules.hint')}</p>
    </div>
  );
}
