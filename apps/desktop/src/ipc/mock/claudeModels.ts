// What each account's Claude Code offers in the preview, as the daemon reads it from Claude Code
// itself: `claude.models`, and what a conversation's controls list. A Claude Code that offers
// something else from now on is a control of the developer page and the tests.
import { CLAUDE_ENGINES } from '@/features/engines/engineModel';
import type { ChatControls, ModelChoice } from '@/gen/proto';
import type { Methods } from '../methods';
import type { ClaudeEngine, ClaudeModels } from '../types';
import type { MockEngines } from './engines';
import type { MockRuntime } from './runtime';

const LEVELS = ['low', 'medium', 'high', 'xhigh', 'max'];

const listed = (
  id: string,
  label: string,
  model: string,
  description: string,
  hasFast: boolean,
) => ({
  id,
  label,
  description,
  model,
  efforts: LEVELS,
  hasFast,
});
const older = (model: string, label: string, hasFast: boolean) => ({
  id: model,
  label,
  model,
  efforts: LEVELS,
  hasFast,
  isOlder: true,
});

/** What the preview's Claude Code lists, its earlier models last. */
export const MOCK_MODELS: readonly ModelChoice[] = [
  listed('opus', 'Opus 5.6', 'claude-opus-5-6', 'For complex work and everyday tasks', false),
  listed('fable', 'Fable 5.2', 'claude-fable-5-2', 'For your toughest challenges', true),
  listed('sonnet', 'Sonnet 5.6', 'claude-sonnet-5-6', 'Most efficient for simpler tasks', false),
  listed('haiku', 'Haiku 5.5', 'claude-haiku-5-5', 'Fastest for quick answers', false),
  older('claude-opus-5-5', 'Opus 5.5', true),
  older('claude-sonnet-5-5', 'Sonnet 5.5', false),
  older('claude-opus-5', 'Opus 5', true),
  older('claude-sonnet-5', 'Sonnet 5', false),
  older('claude-opus-4-8', 'Opus 4.8', true),
];

/** What a newer Claude Code may list one day: a model and an effort nothing here has heard of. */
export const MOCK_NEWER_MODELS: readonly ModelChoice[] = [
  {
    ...listed('opus', 'Opus 6', 'claude-opus-6', 'For complex work and everyday tasks', true),
    efforts: [...LEVELS, 'ultra'],
  },
  ...MOCK_MODELS.slice(1, 4),
  older('claude-opus-5-6', 'Opus 5.6', false),
  ...MOCK_MODELS.slice(4),
];

/** The model the preview's Claude Code picks when none is named. */
const defaultOf = (models: readonly ModelChoice[]) => models[0]?.model;

type ModelControls = Pick<ChatControls, 'models' | 'model' | 'efforts'>;

/** What a conversation's controls say once its `claude` runs `model`, by alias or by full name. */
export function modelControls(models: readonly ModelChoice[], model?: string): ModelControls {
  const asked = model ?? defaultOf(models);
  const row =
    models.find((each) => each.id === asked) ?? models.find((each) => each.model === asked);
  const runs = row?.model ?? asked;
  return { models: [...models], ...(runs ? { model: runs } : {}), efforts: row?.efforts ?? LEVELS };
}

export class MockClaudeModels {
  /** What every account's Claude Code offers now, whichever sign-in it works with. */
  offered: readonly ModelChoice[] = MOCK_MODELS;
  private readonly listeners: (() => void)[] = [];

  constructor(
    private readonly runtime: MockRuntime,
    private readonly engines: MockEngines,
  ) {}

  handlers() {
    const models = ({
      instance,
      engine,
    }: Methods['claude.models']['params']): Methods['claude.models']['result'] => {
      const { id } = this.runtime.findInstance(instance).instance;
      return this.read(id, this.engines.engineFor(id, engine));
    };
    return { 'claude.models': models };
  }

  onChange(listener: () => void): void {
    this.listeners.push(listener);
  }

  /** The accounts' Claude Code is a newer one: it offers `models` from now on. */
  offer(models: readonly ModelChoice[]): void {
    this.offered = models;
    for (const { instance } of this.runtime.state.instances) {
      for (const engine of CLAUDE_ENGINES) {
        this.runtime.emit({ event: 'claude.modelsChanged', data: this.read(instance.id, engine) });
      }
    }
    for (const listener of this.listeners) listener();
  }

  private read(instance: string, engine: ClaudeEngine): ClaudeModels {
    const models = structuredClone([...this.offered]);
    const defaultModel = defaultOf(models);
    return {
      instance,
      engine,
      models,
      ...(defaultModel ? { defaultModel } : {}),
      readAt: this.runtime.timestamp(),
    };
  }
}
