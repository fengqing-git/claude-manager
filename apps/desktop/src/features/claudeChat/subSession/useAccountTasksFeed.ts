import { useEffect } from 'react';
import { useCrewWorkers } from '@/ipc/crewQueries';
import { useInstances } from '@/ipc/queries';
import { noteAccountTasks } from './accountTasks';

/**
 * Keeps each account's task limit and running 協作 tasks noted for sub-session starts,
 * whichever page is on screen: Claude goes on working in accounts nobody is looking at. Mounted
 * once, in the main window.
 */
export function useAccountTasksFeed(): void {
  const { data: views } = useInstances();
  const { data: workers } = useCrewWorkers();
  useEffect(() => {
    if (views) noteAccountTasks(views, workers);
  }, [views, workers]);
}
