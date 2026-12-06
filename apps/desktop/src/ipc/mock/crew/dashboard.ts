// The mock's answer on the project's dashboard (docs/crew.md): the same sample numbers each
// time, with days the command did not run, one metric it printed wrong, and a check on request.
import type { CrewDashboard, CrewMetric, CrewMetricBetter, CrewMetricDay } from '../../types';
import type { CrewState, Handlers } from './state';

const MINUTE = 60_000;
/** How long a check on request runs. */
const CHECK_MS = 1_200;
/** A check that ended this recently is not run again. */
const QUIET_MS = 20_000;
const DAYS = 30;
/** Days ago the command did not run: a weekend, and one more. */
const MISSED = new Set([9, 10, 23]);

interface Sample {
  key: string;
  label: string;
  unit?: string;
  better?: CrewMetricBetter;
  today: number;
  yesterday: number;
  /** Before yesterday: around `base`, by up to `swing`, in steps of `step`. */
  base: number;
  swing: number;
  step: number;
  /** A newer key: read only on its last few days. */
  days?: number;
}

const SAMPLES: readonly Sample[] = [
  {
    key: 'merged',
    label: '今天合併',
    unit: '個任務',
    better: 'up',
    today: 12,
    yesterday: 9,
    base: 8,
    swing: 4,
    step: 1,
  },
  {
    key: 'queue',
    label: '合併佇列',
    unit: '個任務',
    better: 'down',
    today: 4,
    yesterday: 5,
    base: 5,
    swing: 3,
    step: 1,
  },
  {
    key: 'coverage',
    label: '測試覆蓋率',
    unit: '%',
    better: 'up',
    today: 81.4,
    yesterday: 81.9,
    base: 80,
    swing: 2,
    step: 0.1,
  },
  {
    key: 'bundle',
    label: '安裝包大小',
    unit: 'KB',
    better: 'down',
    today: 12_480,
    yesterday: 12_310,
    base: 12_100,
    swing: 300,
    step: 10,
  },
  { key: 'prs', label: '開著的 PR', today: 7, yesterday: 7, base: 6, swing: 3, step: 1, days: 6 },
];

const pad = (value: number) => String(value).padStart(2, '0');

function dayOf(now: number, ago: number): string {
  const at = new Date(now);
  const date = new Date(at.getFullYear(), at.getMonth(), at.getDate() - ago);
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

function sampleOn(sample: Sample, ago: number): number {
  if (ago === 0) return sample.today;
  if (ago === 1) return sample.yesterday;
  const wave = sample.base + sample.swing * Math.sin(ago * 0.9);
  return Math.round(Math.round(wave / sample.step) * sample.step * 100) / 100;
}

function metricOf(sample: Sample, now: number): CrewMetric {
  const { key, label, unit, better, today } = sample;
  const days: CrewMetricDay[] = [];
  for (let ago = Math.min(DAYS, sample.days ?? DAYS) - 1; ago >= 0; ago -= 1) {
    if (!MISSED.has(ago)) days.push({ day: dayOf(now, ago), value: sampleOn(sample, ago) });
  }
  return {
    key,
    label,
    value: today,
    ...(unit ? { unit } : {}),
    ...(better ? { better } : {}),
    days,
  };
}

interface Checks {
  endedAt: number;
  since?: number;
}

const checksOf = new WeakMap<CrewState, Map<string, Checks>>();

/** When the project's command last ended, and since when it runs again, if it does. */
function checks(crew: CrewState, project: string): Checks {
  let projects = checksOf.get(crew);
  if (!projects) {
    projects = new Map();
    checksOf.set(crew, projects);
  }
  let state = projects.get(project);
  if (!state) {
    state = { endedAt: crew.runtime.now() - 4 * MINUTE };
    projects.set(project, state);
  }
  return state;
}

export function dashboardOf(crew: CrewState, project: string, refresh = false): CrewDashboard {
  const view = crew.project(project);
  if (!view.dashboardCommand) return { project, hasCommand: false, metrics: [], problems: [] };
  const now = crew.runtime.now();
  const state = checks(crew, project);
  if (state.since !== undefined && now - state.since >= CHECK_MS) {
    state.endedAt = state.since + CHECK_MS;
    delete state.since;
  }
  if (refresh && state.since === undefined && now - state.endedAt >= QUIET_MS) state.since = now;
  const at = new Date(state.endedAt).toISOString();
  return {
    project,
    hasCommand: true,
    metrics: SAMPLES.map((sample) => metricOf(sample, now)),
    status: 'green',
    readAt: at,
    checkedAt: at,
    problems: [{ kind: 'metric', metric: 6, fault: 'value' }],
    ...(state.since !== undefined ? { isChecking: true } : {}),
  };
}

export function dashboardHandlers(crew: CrewState) {
  return {
    'crew.dashboard': ({ project, refresh }) => dashboardOf(crew, project, refresh === true),
  } satisfies Partial<Handlers>;
}
