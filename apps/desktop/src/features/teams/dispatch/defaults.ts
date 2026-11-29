// Automatic dispatch's fixed vocabulary and the defaults a daemon older than dispatch leaves
// unsaid (docs/team-dispatch.md): the kinds of work, each class's strengths and cost, each
// preset role's kinds, the related kinds, and a team's policy. The daemon keeps the one table
// (`crates/cm-proto/tests/fixtures/dispatch_defaults.json`); `defaults.test.ts` checks this is it.
import type {
  CostTier,
  HostAgentKind,
  ProfileClass,
  Team,
  TeamDispatchPolicy,
  TeamMemberRef,
  TeamRole,
  TeamRolePreset,
  TeamWorkerProfile,
  WorkerEngine,
  WorkKind,
} from '@/ipc/types';

/** The kinds in the order the app lists them: by what they are about, building first. */
export const WORK_KINDS: readonly WorkKind[] = [
  'algorithm',
  'performance',
  'backend',
  'systems',
  'frontend',
  'ui_design',
  'architecture',
  'planning',
  'testing',
  'acceptance',
  'review',
  'debugging',
  'docs',
  'devops',
  'research',
  'data',
  'chores',
  'bulk',
  'long_context',
];

export const PROFILE_CLASSES: readonly ProfileClass[] = [
  'claude_opus',
  'claude_sonnet',
  'claude_haiku',
  'codex',
  'gemini',
  'antigravity',
  'general',
];

export const CLASS_DEFAULTS: Readonly<
  Record<ProfileClass, { strengths: readonly WorkKind[]; cost: CostTier }>
> = {
  claude_opus: {
    strengths: ['architecture', 'ui_design', 'frontend', 'review', 'debugging'],
    cost: 'high',
  },
  claude_sonnet: { strengths: ['backend', 'frontend', 'testing', 'docs'], cost: 'medium' },
  claude_haiku: { strengths: ['chores'], cost: 'low' },
  codex: { strengths: ['algorithm', 'performance', 'backend', 'systems'], cost: 'medium' },
  gemini: { strengths: ['chores', 'bulk', 'data', 'long_context'], cost: 'low' },
  antigravity: { strengths: ['chores', 'bulk', 'data', 'long_context'], cost: 'low' },
  general: { strengths: [], cost: 'medium' },
};

export const PRESETS: readonly TeamRolePreset[] = [
  'lead',
  'research',
  'product',
  'architecture',
  'ui_design',
  'coding',
  'code_review',
  'testing',
  'debugging',
  'acceptance',
  'operations',
  'docs',
];

export const PRESET_KINDS: Readonly<Record<TeamRolePreset, readonly WorkKind[]>> = {
  lead: [],
  research: ['research', 'long_context', 'data'],
  product: ['planning'],
  architecture: ['architecture'],
  ui_design: ['ui_design'],
  coding: ['algorithm', 'performance', 'backend', 'systems', 'frontend', 'chores', 'bulk'],
  code_review: ['review'],
  testing: ['testing'],
  debugging: ['debugging'],
  acceptance: ['acceptance'],
  operations: ['devops'],
  docs: ['docs'],
};

/** Fallback step 2 looks at these, in this order. */
export const RELATED_KINDS: Readonly<Record<WorkKind, readonly WorkKind[]>> = {
  algorithm: ['performance', 'backend', 'systems'],
  performance: ['algorithm', 'systems', 'backend'],
  backend: ['systems', 'algorithm', 'data', 'frontend'],
  systems: ['backend', 'performance', 'devops'],
  frontend: ['ui_design', 'backend'],
  ui_design: ['frontend'],
  architecture: ['backend', 'systems', 'planning'],
  planning: ['research', 'architecture', 'docs'],
  testing: ['acceptance', 'debugging', 'review'],
  acceptance: ['testing', 'review'],
  review: ['testing', 'debugging', 'architecture'],
  debugging: ['testing', 'backend', 'systems', 'frontend'],
  docs: ['chores', 'research', 'planning'],
  devops: ['systems', 'backend'],
  research: ['long_context', 'planning', 'docs'],
  data: ['backend', 'research', 'bulk'],
  chores: ['bulk', 'frontend', 'backend', 'docs'],
  bulk: ['chores', 'data'],
  long_context: ['research', 'docs'],
};

export const DEFAULT_POLICY: TeamDispatchPolicy = {
  cost: 'balanced',
  allowBorrowing: true,
  crossReview: 'risky_or_large',
  leadDoesSmall: true,
  leadMaxMinutes: 10,
};

/** The longest work 監工 may do itself, in minutes (`MAX_LEAD_SELF_MINUTES`). */
export const MAX_LEAD_SELF_MINUTES = 60;
/** The most team tasks that may run at once (`MAX_TEAM_RUNNING`). */
export const MAX_TEAM_RUNNING = 1024;

/** The team's policy, its defaults filling in what a daemon older than dispatch leaves out. */
export function policyOf(team: Pick<Team, 'dispatch'>): TeamDispatchPolicy {
  return { ...DEFAULT_POLICY, ...team.dispatch };
}

/**
 * The kinds a role covers, its main kind first: what the daemon says, else its preset's. A
 * role whose own list is empty comes without `kinds` but with `hasOwnKinds`.
 */
export function kindsOf(role: Pick<TeamRole, 'kinds' | 'hasOwnKinds' | 'preset'>): WorkKind[] {
  if (role.kinds) return [...role.kinds];
  if (role.hasOwnKinds) return [];
  return role.preset ? [...PRESET_KINDS[role.preset]] : [];
}

/** The kinds `teams.setRoleKinds` without a list goes back to: the preset's, none otherwise. */
export function presetKindsOf(role: Pick<TeamRole, 'preset'>): WorkKind[] {
  return role.preset ? [...PRESET_KINDS[role.preset]] : [];
}

export function engineOfAgent(kind: HostAgentKind | undefined): WorkerEngine {
  switch (kind) {
    case 'codex':
      return 'codex';
    case 'claude_code':
      return 'claude';
    case 'gemini':
      return 'gemini';
    case 'antigravity':
      return 'antigravity';
    default:
      return 'other';
  }
}

/** As the daemon's `ProfileClass::of`: a Claude model not known counts as Opus. */
export function classOf(engine: WorkerEngine, model: string | undefined): ProfileClass {
  switch (engine) {
    case 'claude': {
      const name = (model ?? '').toLowerCase();
      if (name.includes('haiku')) return 'claude_haiku';
      if (name.includes('sonnet')) return 'claude_sonnet';
      return 'claude_opus';
    }
    case 'codex':
      return 'codex';
    case 'gemini':
      return 'gemini';
    case 'antigravity':
      return 'antigravity';
    case 'other':
      return 'general';
  }
}

export interface SeatProfile {
  engine: WorkerEngine;
  class: ProfileClass;
  strengths: WorkKind[];
  cost: CostTier;
  /** The person set strengths or cost of their own. */
  isCustom: boolean;
}

/**
 * What the scheduler scores a member by in one role: the person's own strengths and cost where
 * set, else the class of the model this assignment runs (`model`, when it names one) — the
 * daemon's `profiles::effective`. Without `teams.profiles` (an older daemon), the class the
 * worker's kind and model give.
 */
export function seatProfile(
  worker: TeamMemberRef,
  profile: TeamWorkerProfile | undefined,
  fallback: { engine: WorkerEngine; model?: string },
  model: string | undefined,
): SeatProfile {
  const engine = profile?.engine ?? fallback.engine;
  const ownModel = 'account' in worker ? undefined : fallback.model;
  const kind = model ? classOf(engine, model) : (profile?.class ?? classOf(engine, ownModel));
  const custom = profile?.custom;
  return {
    engine,
    class: kind,
    strengths: [...(custom?.strengths ?? CLASS_DEFAULTS[kind].strengths)],
    cost: custom?.cost ?? CLASS_DEFAULTS[kind].cost,
    isCustom: custom?.strengths !== undefined || custom?.cost !== undefined,
  };
}
