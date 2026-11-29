// The debugging task the last final acceptance handed out for one platform of a goal's matrix
// (docs/team-dispatch.md〈沒過〉): one per platform with a failed cell, made for that platform.
import type { TeamIntegration, TeamJob, WorkPlatform } from '@/ipc/types';
import { fixTasksByTitle, fixTitleOf } from '../integration/integrationModel';

/** Whether a debugging task is the one for `platform`: by its platform, else by its title. */
function isFor(job: TeamJob, platform: WorkPlatform): boolean {
  const own = job.place?.work?.platform;
  if (own && own !== 'any') return own === platform;
  return fixTitleOf(job.title)?.platform === platform;
}

export function fixTaskFor(
  integration: TeamIntegration | undefined,
  jobs: readonly TeamJob[] | undefined,
  platform: WorkPlatform,
): TeamJob | undefined {
  const check = integration?.lastCheck;
  if (!integration || check?.when !== 'final' || check.outcome === 'passed') return undefined;
  const named = check.job ? jobs?.find((job) => job.id === check.job) : undefined;
  if (named && isFor(named, platform)) return named;
  return fixTasksByTitle(integration, jobs).find((job) => isFor(job, platform));
}
