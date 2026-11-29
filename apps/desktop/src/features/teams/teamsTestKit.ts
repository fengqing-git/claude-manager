// What the 協作 page's tests share: a quiet mock with the board's sample tasks, and its teams.
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { latestMockTeams, type MockTeams } from '@/ipc/mock/teams';

export function teamsMock(): { connection: MockConnection; teams: MockTeams } {
  const connection = createMockConnection({ live: false, latency: 0 });
  const teams = latestMockTeams();
  if (!teams) throw new Error('the mock made no teams');
  teams.seedSampleJobs();
  return { connection, teams };
}
