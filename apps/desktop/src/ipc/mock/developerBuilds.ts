import type { DevBuild, DevBuildStep } from '../types';
import type { MockRuntime } from './runtime';

/** A build under way; once cancelled, its next step answers `cancelled`. */
export interface DevRun {
  readonly build: DevBuild;
  cancelled: boolean;
  /** Stops what keeps a build going by itself, as in the `building` preview. */
  stop: () => void;
}

/** About how long each step takes in the live preview. */
const STEP_MILLIS: Record<DevBuildStep, number> = {
  check: 480,
  fetch: 900,
  build: 2_500,
  pack: 520,
  install: 640,
};

export interface StepWork {
  /** What the tools write meanwhile, one line after another. */
  lines?: readonly string[];
  /** The step stops the build, so it does not count as done. */
  fails?: boolean;
}

/** What a step says it took: about its time in the preview, a little different each build. */
function tookFor(step: DevBuildStep, build: number): number {
  return Math.round(STEP_MILLIS[step] * (0.85 + ((build * 3 + step.length) % 7) / 20));
}

/** Takes builds through cm-plugin's steps, telling every change. */
export class DevSteps {
  constructor(
    private readonly runtime: MockRuntime,
    private readonly changed: () => void,
  ) {}

  async run(run: DevRun, step: DevBuildStep, work: StepWork = {}): Promise<void> {
    const { build } = run;
    const lines = work.lines ?? [];
    const millis = STEP_MILLIS[step];
    build.step = step;
    build.line = null;
    this.changed();
    if (lines.length === 0) await this.wait(run, work.fails ? millis / 2 : millis);
    for (const line of lines) {
      build.line = line;
      this.changed();
      await this.wait(run, millis / lines.length);
    }
    if (work.fails) return;
    build.line = null;
    build.steps.push({ step, millis: tookFor(step, build.id) });
  }

  private async wait(run: DevRun, milliseconds: number): Promise<void> {
    if (this.runtime.options.live) await this.runtime.sleep(milliseconds);
    if (run.cancelled) this.runtime.fail('cancelled', 'the build was cancelled');
  }
}
