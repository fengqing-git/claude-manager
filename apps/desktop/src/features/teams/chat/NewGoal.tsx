import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { forgetDraft } from '@/features/claudeChat/draft/draftStore';
import { useErrorToast } from '@/features/errors/useErrorToast';
import type { Team } from '@/ipc/types';
import { RoleAvatar } from '../roles/RoleAvatar';
import { LEAD_ROLE } from '../roles/roleName';
import { useStartGoal } from '../useTeamsMutations';
import { useTeamsNav } from '../useTeamsNav';
import conversation from './Conversation.module.css';
import { NEW_GOAL_BOX, requestLeadFocus } from './focusLead';
import { LeadComposer } from './LeadComposer';
import { leadRoleOf } from './leadLine';
import styles from './NewGoal.module.css';
import { TalkButton } from './TalkButton';

/** A goal to start: what the person tells 監工 first becomes its conversation. */
export function NewGoal({
  team,
  takesFocus = false,
}: {
  team: Team;
  /** The person asked for a new goal: the box takes the keyboard as it shows. */
  takesFocus?: boolean;
}) {
  const { t } = useTranslation();
  const go = useTeamsNav();
  const start = useStartGoal();
  const showError = useErrorToast();
  const draftKey = `team-new-goal-${team.id}`;
  const lead = leadRoleOf(team);
  const hasLead = (lead?.members ?? []).some((member) => 'account' in member.worker);
  // The daemon starts a goal in the team's first folder and refuses a team with none.
  const hasFolder = team.folders.length > 0;
  useEffect(() => {
    if (takesFocus) requestLeadFocus(NEW_GOAL_BOX);
  }, [takesFocus]);
  const blocked = !hasLead
    ? t('teams.newGoal.noLeadShort')
    : !hasFolder
      ? t('teams.newGoal.noFolderShort')
      : undefined;
  return (
    <section className={conversation.panel} aria-label={t('teams.newGoal.title')}>
      <div className={styles.intro}>
        {lead && <RoleAvatar team={team.id} role={lead} size="xlarge" className={styles.tile} />}
        <h2 className={styles.title}>{t('teams.newGoal.title')}</h2>
        <p className={styles.body}>
          {!hasLead
            ? t('teams.newGoal.noLead')
            : !hasFolder
              ? t('teams.newGoal.noFolder')
              : t('teams.newGoal.body')}
        </p>
        {/* The one way forward for a team that cannot start a goal yet. */}
        {!hasLead ? (
          <TalkButton variant="primary" onPress={() => go({ tab: 'lineup', role: LEAD_ROLE })}>
            {t('teams.newGoal.addLead')}
          </TalkButton>
        ) : (
          !hasFolder && (
            <TalkButton variant="primary" onPress={() => go({ file: 'folders' }, { push: true })}>
              {t('teams.newGoal.addFolder')}
            </TalkButton>
          )
        )}
      </div>
      <div className={conversation.composerSlot}>
        <LeadComposer
          team={team}
          target={{
            kind: 'start',
            draftKey,
            isPending: start.isPending,
            blocked,
            onStart: (text) =>
              start.mutate(
                { team: team.id, text },
                {
                  onSuccess: (goal) => {
                    forgetDraft(draftKey);
                    go({ goal: goal.id });
                  },
                  onError: (error) => showError(error),
                },
              ),
          }}
        />
      </div>
    </section>
  );
}
