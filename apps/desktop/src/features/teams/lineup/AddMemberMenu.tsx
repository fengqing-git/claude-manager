import { Plus } from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { Button, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AgentSheet } from '@/features/team/agents/AgentSheet';
import type { HostAgent, InstanceView, TeamRole } from '@/ipc/types';
import { workerKey } from '../model/workers';
import { LEAD_ROLE, roleName } from '../roles/roleName';
import styles from './AddMemberMenu.module.css';
import { type Candidate, candidatesFor } from './lineupModel';
import { PlainItem, PlainMenu, PlainSection, PlainSeparator } from './PlainMenu';
import { SeatFace } from './SeatFace';

const NEW_AGENT = '__new_agent__';

/**
 * The keyboard's way to add a member, and the mouse's other one: a menu of the accounts, and
 * for any role but 監工 the agents on this computer, not yet in the role. It opens from the
 * lane's round 「＋」 or, for a role with nobody, from its whole empty place.
 */
export function AddMemberMenu({
  role,
  instances,
  agents,
  onAdd,
  children,
  triggerClassName,
  triggerLabel,
}: {
  role: TeamRole;
  instances: readonly InstanceView[] | undefined;
  agents: readonly HostAgent[] | undefined;
  onAdd: (candidate: Candidate) => void;
  /** What the trigger shows; a plus by default. */
  children?: ReactNode;
  triggerClassName?: string;
  triggerLabel?: string;
}) {
  const { t } = useTranslation();
  const [isAddingAgent, setAddingAgent] = useState(false);
  const name = roleName(role, t);
  const { accounts, agents: here } = candidatesFor(role, instances, agents);
  const all = [...accounts, ...here];
  const isLead = role.id === LEAD_ROLE;
  const item = (candidate: Candidate) => (
    <PlainItem
      key={workerKey(candidate.worker)}
      id={workerKey(candidate.worker)}
      textValue={candidate.name}
      icon={
        <SeatFace
          worker={candidate.worker}
          name={candidate.name}
          instances={instances}
          agents={agents}
          size="small"
          className={styles.face}
        />
      }
    >
      {candidate.name}
    </PlainItem>
  );
  return (
    <>
      <MenuTrigger>
        <Button
          className={triggerClassName ?? styles.round}
          aria-label={triggerLabel ?? t('teamsSettings.lane.add', { role: name })}
        >
          {children ?? <Plus aria-hidden="true" />}
        </Button>
        <PlainMenu
          aria-label={t('teamsSettings.lane.addMenu', { role: name })}
          placement="bottom start"
          onAction={(key) => {
            if (key === NEW_AGENT) {
              setAddingAgent(true);
              return;
            }
            const found = all.find((candidate) => workerKey(candidate.worker) === key);
            if (found) onAdd(found);
          }}
        >
          <PlainSection title={t('teamsSettings.lane.accounts')}>
            {accounts.length > 0 ? (
              accounts.map(item)
            ) : (
              <PlainItem id="__no_accounts__" isDisabled>
                {t('teamsSettings.lane.noAccounts')}
              </PlainItem>
            )}
          </PlainSection>
          {!isLead && (
            <PlainSection title={t('teamsSettings.lane.agents')}>
              {here.length > 0 ? (
                here.map(item)
              ) : (
                <PlainItem id="__no_agents__" isDisabled>
                  {t('teamsSettings.lane.noAgents')}
                </PlainItem>
              )}
            </PlainSection>
          )}
          {!isLead && <PlainSeparator />}
          {!isLead && (
            <PlainItem id={NEW_AGENT} icon={<Plus />}>
              {t('teamsSettings.lane.newAgent')}
            </PlainItem>
          )}
        </PlainMenu>
      </MenuTrigger>
      {isAddingAgent && <AgentSheet isOpen onOpenChange={(open) => setAddingAgent(open)} />}
    </>
  );
}
