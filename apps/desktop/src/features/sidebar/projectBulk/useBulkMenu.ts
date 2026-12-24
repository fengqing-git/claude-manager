import { useTranslation } from 'react-i18next';
import type { AwayFolder } from '../awayFolder';
import type { ProjectAction, ProjectFacts } from '../sidebarMenuItems';
import type { ProjectGroup } from '../sidebarTree';
import type { ProjectBulk } from './useProjectBulk';

type BulkAction = Extract<ProjectAction, 'openAll' | 'stopOpening' | 'closeAll'>;

export interface BulkItem {
  name: string;
  /** How many it is about, at the row's end. */
  figure: string;
  /** Its name with that in it, for a screen reader. */
  label: string;
  /** Why it is greyed out, where it can be. */
  reason?: string | undefined;
  run(): void;
}

/** What a folder's menu says of opening and closing all of its conversations. */
export function useBulkMenu(
  project: ProjectGroup,
  bulk: ProjectBulk,
  away: AwayFolder | null,
): {
  facts: Pick<ProjectFacts, 'openable' | 'closable' | 'opening'>;
  items: Record<BulkAction, BulkItem>;
} {
  const { t } = useTranslation();
  const { run } = bulk;
  const { openable, closable, running } = bulk.countsOf(project);
  const { done, total } = run ?? { done: 0, total: 0 };
  const whyNotOpen = () => {
    if (project.isLinuxOnly) return away?.state ?? t('sidebar.project.linuxOnlyShort');
    if (openable === 0) return t(`sidebar.bulk.why.${running > 0 ? 'allOpen' : 'cannotOpen'}`);
    return run ? t('sidebar.bulk.why.opening', { name: run.name }) : undefined;
  };
  return {
    facts: {
      openable,
      closable,
      opening: run === null ? null : run.project === project.key ? 'here' : 'elsewhere',
    },
    items: {
      openAll: {
        name: t('sidebar.bulk.open'),
        figure: `${openable}`,
        label: t('sidebar.bulk.openCount', { count: openable }),
        reason: whyNotOpen(),
        run: () => bulk.openAll(project.key),
      },
      stopOpening: {
        name: t('sidebar.bulk.stop'),
        figure: `${done}/${total}`,
        label: t('sidebar.bulk.stopCount', { done, total }),
        run: bulk.stop,
      },
      closeAll: {
        name: t('sidebar.bulk.close'),
        figure: `${closable}`,
        label: t('sidebar.bulk.closeCount', { count: closable }),
        reason: t('sidebar.bulk.why.noneOpen'),
        run: () => bulk.closeAll(project.key),
      },
    },
  };
}
