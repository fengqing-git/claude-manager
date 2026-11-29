import type { TeamJob } from '../../types';
import { cliTranscript } from './cliRun';
import { codexTranscript } from './codexRun';
import { configTranscript } from './configHistory';
import { type Flavor, genericTranscript } from './genericRun';
import type { JobTranscript } from './kit';
import { loginTranscript } from './loginRun';

/** The sample tasks that come with a script; the rest get a short one from their state. */
const SCRIPTS: Readonly<Record<string, (job: TeamJob) => JobTranscript>> = {
  t7k2a: loginTranscript,
  tl0ng: configTranscript,
  ta1x7: codexTranscript,
  tg0s5: cliTranscript,
};

export function transcriptFor(job: TeamJob, flavor: Flavor): JobTranscript {
  return SCRIPTS[job.id]?.(job) ?? genericTranscript(job, flavor);
}
