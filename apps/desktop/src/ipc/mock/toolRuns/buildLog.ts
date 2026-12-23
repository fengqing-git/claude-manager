// A build on the computer, followed with one look after another: what the samples end in, and what
// the preview plays on from there.
import type { Called } from './lines';

const CRATES = [
  ...['serde v1.0.228', 'tokio v1.48.0', 'rustls v0.23.35', 'hyper v1.8.1', 'reqwest v0.12.24'],
  ...['sqlx v0.8.6', 'image v0.25.9', 'tracing v0.1.43', 'app-model v0.4.2', 'app-store v0.4.2'],
  ...['app-report v0.4.2', 'app-export v0.4.2', 'app-sync v0.4.2', 'app-ui v0.4.2', 'app v0.4.2'],
];

export const TOTAL_STEPS = 412;

/** One look at the build, `at` looks in; `of` looks see it to its end. */
export function jobLook(job: string, at: number, of: number): Called {
  const built = Math.round(((at + 1) / of) * TOTAL_STEPS);
  const from = Math.floor((at / of) * CRATES.length);
  const until = Math.max(from + 1, Math.floor(((at + 1) / of) * CRATES.length));
  const lines = CRATES.slice(from, until).map((crate) => `   Compiling ${crate}`);
  const isLast = at === of - 1;
  const state = isLast ? 'exited with code 0' : 'running';
  return {
    name: 'mcp__host__job_read',
    input: { job, wait_ms: 60_000 },
    output: [
      `job ${job}: ${state} · next offset ${1800 + at * 640}`,
      ...lines,
      isLast
        ? '    Finished `release` profile [optimized] target(s) in 4m 12s'
        : `    Building [${'='.repeat(Math.round(built / 20))}>] ${built}/${TOTAL_STEPS}: ${CRATES[until - 1]?.split(' ')[0]}`,
    ].join('\n'),
    seconds: 5,
  };
}

export const queueLook: Called = {
  name: 'mcp__host__build_queue',
  input: {},
  output:
    '1 of 2 build slots in use\nrunning: this session · for 2 min · `pnpm build:app`\nNothing waits.',
  seconds: 1,
};
