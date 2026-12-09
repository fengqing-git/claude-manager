import {
  ChevronRight,
  FolderGit2,
  FolderSearch,
  Gauge,
  Send,
  Server,
  SquareTerminal,
} from 'lucide-react';
import { type ReactNode, useState } from 'react';
import { Button } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewProject } from '@/ipc/types';
import { WorktreesSheet } from '../../worktrees/WorktreesSheet';
import { Section } from '../Section';
import { DashboardCommandSheet } from './DashboardCommandSheet';
import { HandInSheet } from './HandInSheet';
import { MachineCommandSheet } from './MachineCommandSheet';
import { MemberCommandsSheet } from './MemberCommandsSheet';
import { ReadFoldersSheet } from './ReadFoldersSheet';
import styles from './WorkflowSection.module.css';

type Panel = 'handIn' | 'commands' | 'readFolders' | 'worktrees' | 'machine' | 'dashboard';

const SHEETS = {
  handIn: HandInSheet,
  commands: MemberCommandsSheet,
  readFolders: ReadFoldersSheet,
  worktrees: WorktreesSheet,
  machine: MachineCommandSheet,
  dashboard: DashboardCommandSheet,
} as const;

interface Row {
  id: Panel;
  icon: ReactNode;
  title: string;
  summary: string;
}

/** How work is handed in, what members may run and read, the worktrees, the machines and the
 * dashboard. */
export function WorkflowSection({ project }: { project: CrewProject }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState<Panel | null>(null);
  const spares = project.spareWorktrees ?? 0;
  const rows: Row[] = [
    {
      id: 'handIn',
      icon: <Send />,
      title: t('crewPanels.workflow.handIn'),
      summary: t(
        project.handIn?.command ? 'crewPanels.workflow.handInOn' : 'crewPanels.workflow.handInOff',
      ),
    },
    {
      id: 'commands',
      icon: <SquareTerminal />,
      title: t('crewPanels.workflow.commands'),
      summary: t('crewPanels.workflow.commandsCount', {
        count: project.memberCommands?.length ?? 0,
      }),
    },
    {
      id: 'readFolders',
      icon: <FolderSearch />,
      title: t('crewPanels.workflow.readFolders'),
      summary: t('crewPanels.workflow.readFoldersCount', {
        count: project.memberReadFolders?.length ?? 0,
      }),
    },
    {
      id: 'worktrees',
      icon: <FolderGit2 />,
      title: t('crewPanels.workflow.worktrees'),
      summary: [
        ...(spares > 0 ? [t('crewPanels.workflow.spares', { count: spares })] : []),
        t(
          project.keepMergedWorktrees
            ? 'crewPanels.workflow.keptAfterMerge'
            : 'crewPanels.workflow.cleanedAfterMerge',
        ),
      ].join(' · '),
    },
    {
      id: 'machine',
      icon: <Server />,
      title: t('crewPanels.workflow.machine'),
      summary: t(project.machineCommand ? 'crewPanels.workflow.set' : 'crewPanels.workflow.notSet'),
    },
    {
      id: 'dashboard',
      icon: <Gauge />,
      title: t('crewPanels.workflow.dashboard'),
      summary: t(
        project.dashboardCommand ? 'crewPanels.workflow.set' : 'crewPanels.workflow.notSet',
      ),
    },
  ];
  const SheetOf = open ? SHEETS[open] : null;
  return (
    <Section title={t('crewPanels.workflow.title')}>
      <ul className={styles.list}>
        {rows.map((row) => (
          <li key={row.id}>
            <Button className={styles.row} aria-haspopup="dialog" onPress={() => setOpen(row.id)}>
              <span className={styles.icon} aria-hidden="true">
                {row.icon}
              </span>
              <span className={styles.title}>{row.title}</span>
              <span className={styles.summary}>{row.summary}</span>
              <ChevronRight className={styles.chevron} aria-hidden="true" />
            </Button>
          </li>
        ))}
      </ul>
      {SheetOf && (
        <SheetOf
          project={project}
          isOpen
          onOpenChange={(isOpen: boolean) => {
            if (!isOpen) setOpen(null);
          }}
        />
      )}
    </Section>
  );
}
