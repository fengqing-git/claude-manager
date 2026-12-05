import { useMemo } from 'react';
import { useFolders } from '@/ipc/queries';
import type { CrewProject } from '@/ipc/types';

/** Folders crew members can change: the project's own first, then any shared for writing. */
export function useWritableFolders({ folders }: Pick<CrewProject, 'folders'>): string[] {
  const { data: shared } = useFolders();
  return useMemo(() => {
    const written = (shared ?? [])
      .filter((folder) => folder.instances.some((id) => !folder.readOnly.includes(id)))
      .map((folder) => folder.path);
    return [...new Set([...folders, ...written])];
  }, [folders, shared]);
}
