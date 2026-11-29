import { useEffect } from 'react';
import { useInstances, useTeamJobs } from '@/ipc/queries';
import { noteAccountTasks } from './accountTasks';

/**
 * Keeps each account's task limit and running delegated tasks noted for sub-session starts,
 * whichever page is on screen: Claude goes on working in accounts nobody is looking at. Mounted
 * once, in the main window.
 */
export function useAccountTasksFeed(): void {
  const { data: views } = useInstances();
  const { data: jobs } = useTeamJobs();
  useEffect(() => {
    if (views) noteAccountTasks(views, jobs);
  }, [views, jobs]);
}
