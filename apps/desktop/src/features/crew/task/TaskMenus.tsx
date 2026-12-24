import { ChevronDown, Ellipsis } from 'lucide-react';
import { Button as AriaButton, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useFileElsewhere } from '@/features/claudeChat/useFileElsewhere';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useCrewOpenTasks } from '@/ipc/crewQueries';
import { useHost } from '@/ipc/DaemonProvider';
import type { CrewProject, CrewTask } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import { announce } from '@/ui/LiveRegion';
import { Menu, MenuItem, MenuSection } from '@/ui/Menu';
import { taskLine } from '../model/taskWords';
import { MemberAvatar } from '../people/MemberAvatar';
import { useRecentTasks } from '../recentTasks';
import { useWordContext } from '../useWordContext';
import styles from './TaskHeader.module.css';

/** The tasks looked at lately in this project, the one shown aside. */
export function RecentMenu({
  project,
  task,
  onOpen,
}: {
  project: CrewProject;
  task: CrewTask;
  onOpen: (task: string) => void;
}) {
  const { t } = useTranslation();
  const context = useWordContext(project);
  const { data: tasks } = useCrewOpenTasks(project.id);
  const recents = useRecentTasks(project.id)
    .filter((id) => id !== task.id)
    .flatMap((id) => tasks?.find((one) => one.id === id) ?? []);
  if (recents.length === 0) return null;
  return (
    <MenuTrigger>
      <AriaButton className={styles.recent} aria-label={t('crew.task.recent')}>
        <ChevronDown size={14} strokeWidth={2} aria-hidden="true" />
      </AriaButton>
      <Menu
        aria-label={t('crew.task.recent')}
        placement="bottom start"
        onAction={(id) => onOpen(String(id))}
      >
        <MenuSection title={t('crew.task.recent')}>
          {recents.map((one) => {
            const member = context.memberOf(one.member);
            return (
              <MenuItem
                key={one.id}
                id={one.id}
                textValue={one.title}
                icon={member && <MemberAvatar project={project.id} member={member} size={20} />}
                detail={taskLine(one, context, t).text}
              >
                {one.title}
              </MenuItem>
            );
          })}
        </MenuSection>
      </Menu>
    </MenuTrigger>
  );
}

/** Its branch and work folder. */
export function MoreMenu({ task }: { task: CrewTask }) {
  const { t } = useTranslation();
  const host = useHost();
  const showError = useErrorToast();
  const sayElsewhere = useFileElsewhere('folder');
  const { branch, worktree } = task;
  if (!branch && !worktree) return null;
  return (
    <MenuTrigger>
      <IconButton label={t('crew.task.more')} icon={<Ellipsis />} size="small" />
      <Menu
        aria-label={t('crew.task.more')}
        placement="bottom end"
        onAction={(action) => {
          if (action === 'branch' && branch) {
            void host.copyText(branch).then(() => announce(t('crew.task.branchCopied')));
          }
          if (action === 'folder' && worktree) {
            if (sayElsewhere) sayElsewhere();
            else void host.revealInFinder(worktree).catch((error: unknown) => showError(error));
          }
        }}
      >
        {branch && (
          <MenuItem id="branch" detail={branch}>
            {t('crew.task.copyBranch')}
          </MenuItem>
        )}
        {worktree && <MenuItem id="folder">{t('crew.task.openFolder')}</MenuItem>}
      </Menu>
    </MenuTrigger>
  );
}
