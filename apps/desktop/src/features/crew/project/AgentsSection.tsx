import { Plus } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useHostAgents } from '@/ipc/queries';
import type { HostAgent } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { IconButton } from '@/ui/IconButton';
import { AgentRow } from './AgentRow';
import { AgentSheet } from './agents/AgentSheet';
import styles from './ProjectSheet.module.css';
import { Section } from './Section';

/** The agents on this computer, for every project: added, changed and removed here. */
export function AgentsSection() {
  const { t } = useTranslation();
  const { data: agents } = useHostAgents();
  const [editing, setEditing] = useState<HostAgent | 'new' | null>(null);
  const rows = useListMotion(agents, (agent) => agent.id);
  return (
    <Section
      title={t('crewLineup.project.agents')}
      about={t('crewLineup.agent.hint')}
      action={
        <IconButton
          label={t('crewLineup.editor.newAgent')}
          icon={<Plus />}
          size="small"
          onPress={() => setEditing('new')}
        />
      }
    >
      {rows.entries.length > 0 && (
        <ul className={styles.list} {...rows.listProps}>
          {rows.entries.map((entry) => {
            const agent = entry.item;
            return (
              <li key={entry.key} className={styles.item} {...rows.rowProps(entry)}>
                <AgentRow agent={agent} onEdit={() => setEditing(agent)} />
              </li>
            );
          })}
        </ul>
      )}
      {editing !== null && (
        <AgentSheet
          {...(editing === 'new' ? {} : { agent: editing })}
          isOpen
          onOpenChange={(isOpen) => {
            if (!isOpen) setEditing(null);
          }}
        />
      )}
    </Section>
  );
}
