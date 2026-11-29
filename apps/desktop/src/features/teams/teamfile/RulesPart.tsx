import type { TFunction } from 'i18next';
import { Button } from 'react-aria-components';
import { Trans, useTranslation } from 'react-i18next';
import { NEARLY_FULL_PERCENT } from '@/features/team/quotaModel';
import type { Team, TeamRole, TeamRules } from '@/ipc/types';
import { LEAD_ROLE, roleName } from '../roles/roleName';
import { MAX_FAILURES_BEFORE_SWITCH } from '../settings/limits';
import { roleUpdate } from '../settings/roles/roleUpdate';
import { useQueuedTeamChange } from '../settings/teamMutations';
import { escapedValues } from '../transValues';
import { useTeamsNav } from '../useTeamsNav';
import { FixedChip, SentencePick } from './SentencePick';
import styles from './TeamFile.module.css';

const FAILURE_COUNTS = Array.from({ length: MAX_FAILURES_BEFORE_SWITCH }, (_, index) => index + 1);

/** What a role sets for itself, in a few words. */
function ownWords(role: TeamRole, t: TFunction): string {
  const { fiveHourSwitches, failuresSwitch } = role.rules;
  return [
    fiveHourSwitches === undefined
      ? null
      : t(
          fiveHourSwitches
            ? 'teamsSettings.rules.own.fiveHourOn'
            : 'teamsSettings.rules.own.fiveHourOff',
        ),
    failuresSwitch === undefined
      ? null
      : t(
          failuresSwitch
            ? 'teamsSettings.rules.own.failuresOn'
            : 'teamsSettings.rules.own.failuresOff',
        ),
  ]
    .filter(Boolean)
    .join(t('common.listSeparator'));
}

/**
 * 換人, as sentences: when a task goes to the next member. The team decides a 5-hour limit and
 * repeated failures; the rest is always so and says 「固定」. A role that decides for itself is
 * named, with the way back to the team's rules.
 */
export function RulesPart({ team }: { team: Team }) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const queue = useQueuedTeamChange();
  const { rules } = team;
  const set = (patch: Partial<TeamRules>) =>
    void queue('teams.update', team.id, (latest) => ({
      team: latest.id,
      rules: { ...latest.rules, ...patch },
    }));
  const own = team.roles.filter(
    (role) =>
      role.id !== LEAD_ROLE &&
      (role.rules.fiveHourSwitches !== undefined || role.rules.failuresSwitch !== undefined),
  );

  const fiveHour = (
    <SentencePick
      label={t('teamsSettings.file.rules.fiveHourLabel')}
      value={rules.fiveHourSwitches ? 'switch' : 'wait'}
      options={[
        { id: 'wait', label: t('teamsSettings.file.rules.wait') },
        { id: 'switch', label: t('teamsSettings.file.rules.switchNow') },
      ]}
      onChange={(choice) => set({ fiveHourSwitches: choice === 'switch' })}
    />
  );
  const failures = (
    <SentencePick
      label={t('teamsSettings.file.rules.failuresLabel')}
      value={rules.failuresSwitch ? 'switch' : 'stay'}
      options={[
        { id: 'switch', label: t('teamsSettings.file.rules.switchNext') },
        { id: 'stay', label: t('teamsSettings.file.rules.stay') },
      ]}
      onChange={(choice) => set({ failuresSwitch: choice === 'switch' })}
    />
  );
  const count = (
    <SentencePick
      label={t('teamsSettings.file.rules.countLabel')}
      value={rules.failuresBeforeSwitch}
      options={FAILURE_COUNTS.map((value) => ({
        id: value,
        label: t('teamsSettings.file.times', { count: value }),
      }))}
      onChange={(failuresBeforeSwitch) => set({ failuresBeforeSwitch })}
    />
  );
  const fixed = (key: string, values: Record<string, string | number> = {}) => (
    <p className={styles.sentence} data-fixed="">
      <Trans i18nKey={key as never} values={values} components={{ b: <b /> }} />
      <FixedChip />
    </p>
  );

  return (
    <div className={styles.sentences}>
      <p className={styles.sentence}>
        <Trans
          i18nKey={
            rules.fiveHourSwitches
              ? 'teamsSettings.file.rules.fiveHourSwitch'
              : 'teamsSettings.file.rules.fiveHourWait'
          }
          components={{ b: <b />, pick: fiveHour }}
        />
      </p>
      <p className={styles.sentence}>
        {rules.failuresSwitch ? (
          <Trans
            i18nKey="teamsSettings.file.rules.failuresSwitch"
            components={{ count, pick: failures }}
          />
        ) : (
          <Trans i18nKey="teamsSettings.file.rules.failuresStay" components={{ pick: failures }} />
        )}
      </p>
      {fixed('teamsSettings.file.rules.weekly')}
      {fixed('teamsSettings.file.rules.nearLimit', {
        fiveHour: NEARLY_FULL_PERCENT.five_hour,
        weekly: NEARLY_FULL_PERCENT.weekly,
      })}
      {fixed('teamsSettings.file.rules.signIn')}
      {fixed('teamsSettings.file.rules.held')}
      {fixed('teamsSettings.file.rules.lead')}
      {fixed('teamsSettings.file.rules.nobody')}
      {own.length > 0 && (
        <div className={styles.own}>
          <span className={styles.ownTitle}>{t('teamsSettings.file.rules.ownTitle')}</span>
          {own.map((role) => (
            <p key={role.id} className={styles.ownLine}>
              <span>
                <Trans
                  i18nKey="teamsSettings.file.rules.own"
                  values={escapedValues({ role: roleName(role, t), rules: ownWords(role, t) })}
                  shouldUnescape
                  components={{
                    role: (
                      <Button
                        className={styles.inlineLink}
                        onPress={() =>
                          go({ tab: 'lineup', role: role.id, file: undefined, section: undefined })
                        }
                      />
                    ),
                  }}
                />
              </span>
              <Button
                className={styles.textButton}
                onPress={() =>
                  void queue('teams.updateRole', team.id, (latest) => {
                    const now = latest.roles.find((one) => one.id === role.id);
                    return now ? roleUpdate(latest.id, now, { rules: {} }) : null;
                  })
                }
              >
                {t('teamsSettings.file.rules.useTeam')}
              </Button>
            </p>
          ))}
        </div>
      )}
    </div>
  );
}
