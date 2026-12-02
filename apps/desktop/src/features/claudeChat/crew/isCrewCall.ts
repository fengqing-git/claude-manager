import { crewToolOf } from './crewTools';
import { pastTeamTool } from './pastTeam';

/** A call of 協作's, today's or from before crews. */
export function isCrewCall(tool: string): boolean {
  return crewToolOf(tool) !== null || pastTeamTool(tool) !== null;
}
