import { useQuery } from '@tanstack/react-query';
import type { AppLocation } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { queryKeys } from '@/ipc/queryKeys';

/** Runs from a place it can't replace itself in, and moving it to Applications would help. */
export function shouldMoveToApplications(location: AppLocation | null | undefined): boolean {
  return Boolean(
    location && (location.isTranslocated || !location.isWritable) && location.applications,
  );
}

/** Where the app runs from on disk; nothing when the shell can't tell. */
export function useAppLocation() {
  const host = useHost();
  return useQuery({
    queryKey: queryKeys.appLocation,
    queryFn: () => host.appLocation(),
    retry: false,
  });
}
