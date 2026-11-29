import { useTeamJobs } from '@/ipc/queries';
import type { ToolItem } from '../chatModel';
import { cardView } from './cardModel';
import { JobCard } from './JobCard';
import { OrdersCard } from './OrdersCard';
import { delegateInput, teamToolOf } from './teamTools';

/**
 * A task handed to another account, in place of the call that handed it over: who took it, how
 * far it is, what came of it, and what to do next.
 */
export function TeamTaskCard({ tabId, tool }: { tabId: string; tool: ToolItem }) {
  const { data: jobs } = useTeamJobs();
  if (teamToolOf(tool.tool) === 'create_tasks') return <OrdersCard tabId={tabId} tool={tool} />;
  return <JobCard view={cardView(tool, jobs)} input={delegateInput(tool.input)} tabId={tabId} />;
}
