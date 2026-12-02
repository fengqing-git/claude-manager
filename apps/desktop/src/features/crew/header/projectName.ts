import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import { useInstances } from '@/ipc/queries';
import type { CrewProject, InstanceView } from '@/ipc/types';

type Named = Pick<CrewProject, 'name' | 'fromAccount' | 'folders'>;

/** A project's name: the person's, else its first folder's, else the account's it came from. */
export function projectName(
  project: Named,
  instances: readonly InstanceView[] | undefined,
  t: TFunction,
): string {
  if (project.name) return project.name;
  const folder = project.folders[0]?.split(/[\\/]/).filter(Boolean).pop();
  if (folder) return folder;
  const account = instances?.find((view) => view.instance.id === project.fromAccount)?.instance
    .name;
  return account ? t('crew.project.fromAccount', { account }) : t('crew.project.unnamed');
}

export function useProjectName(): (project: Named) => string {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  return (project) => projectName(project, instances, t);
}

const segmenter = typeof Intl.Segmenter === 'function' ? new Intl.Segmenter() : null;

/** Two letters for a Latin name (「Claude Manager 開發」 → CM), else its first character. */
export function monogram(name: string): string {
  const latin = name.match(/[A-Za-z0-9]+/g) ?? [];
  if (latin.length >= 2) return `${latin[0]?.[0] ?? ''}${latin[1]?.[0] ?? ''}`.toUpperCase();
  const trimmed = name.trim();
  const first = segmenter
    ? segmenter.segment(trimmed)[Symbol.iterator]().next().value?.segment
    : [...trimmed][0];
  return (first ?? '?').toLocaleUpperCase();
}
