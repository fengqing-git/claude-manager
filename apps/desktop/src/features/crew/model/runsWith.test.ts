import { beforeAll, describe, expect, it } from 'vitest';
import { modelRows } from '@/features/claudeChat/modelCatalog';
import { i18n } from '@/i18n';
import type { AgentOptions, CrewTask, HostAgent } from '@/ipc/types';
import { runsWith, runsWithWords } from './runsWith';

type Shown = Pick<CrewTask, 'worker' | 'model' | 'effort' | 'tier'>;

const account: Shown = { worker: { account: '00000000-0000-4000-8000-000000000001' } };
const codexTask: Shown = { worker: { agent: 'a1cx' } };

const codex: HostAgent = {
  id: 'a1cx',
  name: 'Codex',
  kind: 'codex',
  program: '/bin/codex',
  args: [],
  concurrency: 1,
};

const options: AgentOptions = {
  models: [
    {
      id: 'gpt-5.5-codex',
      label: 'GPT-5.5-Codex',
      efforts: ['low', 'medium', 'high', 'xhigh'],
      defaultEffort: 'medium',
      tiers: [{ id: 'ultrafast', label: 'Ultrafast!' }],
      isDefault: true,
    },
    { id: 'gpt-5.5-mini', label: 'GPT-5.5-Mini', efforts: [], isDefault: false },
  ],
};

/** What the account's Claude Code offers. */
const offered = modelRows([
  { id: 'opus', label: 'Opus 6', model: 'claude-opus-6', efforts: ['high', 'ultra'] },
  { id: 'sonnet', label: 'Sonnet 5.6', model: 'claude-sonnet-5-6', efforts: ['high'] },
  { id: 'haiku', label: 'Haiku 5.5', model: 'claude-haiku-5-5', efforts: [] },
]);

const t = i18n.t.bind(i18n);

function shown(task: Shown, agent?: HostAgent, read?: AgentOptions, rows = offered) {
  const runs = runsWith(task, agent, read, rows);
  return { ...runsWithWords(runs, t), speed: runs.speed };
}

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('what a task works with', () => {
  it('reads as the default while only its account’s Claude Code knows', () => {
    expect(shown(account)).toEqual({
      model: '預設模型',
      effort: '預設強度',
      sentence: '模型：預設，推理強度：預設',
      speed: null,
    });
    expect(shown({ ...account, model: 'default', effort: 'auto' }).model).toBe('預設模型');
  });

  it('names a Claude model however it is spelled, and the effort by the lineup’s word', () => {
    expect(shown({ ...account, model: 'claude-opus-5-5[1m]', effort: 'xhigh' })).toEqual({
      model: 'Opus 5.5',
      effort: '極高強度',
      sentence: '模型：Opus 5.5，推理強度：極高',
      speed: null,
    });
    expect(shown({ ...account, model: 'sonnet' }).model).toBe('Sonnet 5.6');
    // Before the list is read, an alias says its family alone.
    expect(shown({ ...account, model: 'sonnet' }, undefined, undefined, []).model).toBe('Sonnet');
    // No speed for an account, whatever came along.
    expect(shown({ ...account, tier: 'priority' }).speed).toBeNull();
  });

  it('names a model and an effort nobody here knows, and none for one that takes none', () => {
    expect(shown({ ...account, model: 'claude-opus-6', effort: 'ultra' })).toMatchObject({
      model: 'Opus 6',
      effort: '極致強度',
    });
    expect(shown({ ...account, model: 'haiku' })).toMatchObject({
      model: 'Haiku 5.5',
      effort: null,
    });
  });

  it('takes a Codex model by its own name, with its speed', () => {
    expect(
      shown(
        { ...codexTask, model: 'gpt-5.5-codex', effort: 'high', tier: 'ultrafast' },
        codex,
        options,
      ),
    ).toEqual({
      model: 'GPT-5.5-Codex',
      effort: '高強度',
      sentence: '模型：GPT-5.5-Codex，推理強度：高',
      speed: 'Ultrafast!',
    });
    expect(shown({ ...codexTask, tier: 'default' }, codex, options).speed).toBeNull();
    expect(shown({ ...codexTask, tier: 'priority' }, codex).speed).toBe('Fast');
  });

  it('fills what the task does not say from the agent and its list', () => {
    expect(shown(codexTask, codex, options)).toMatchObject({
      model: 'GPT-5.5-Codex',
      effort: '中強度',
    });
    const set = { ...codex, model: 'gpt-5.5-mini-x', effort: 'low' };
    expect(shown(codexTask, set)).toMatchObject({ model: 'gpt-5.5-mini-x', effort: '低強度' });
    // Nothing read yet, nothing set: its own default.
    expect(shown(codexTask, codex)).toMatchObject({ model: '預設模型', effort: '預設強度' });
    expect(shown(codexTask)).toMatchObject({ model: '預設模型', effort: '預設強度' });
  });

  it('shows an agent CLI’s own effort only with its own model, as its runs are given it', () => {
    const cli: HostAgent = {
      ...codex,
      kind: 'cli',
      cli: { id: 'opencode', name: 'OpenCode', takesModel: true },
      model: 'p/own',
      effort: 'max',
    };
    const listed: AgentOptions = {
      models: [
        {
          id: 'p/listed',
          label: 'Listed',
          efforts: ['medium', 'high'],
          defaultEffort: 'medium',
          isDefault: false,
        },
      ],
    };
    const seen = (task: Partial<Shown>) => {
      const { model, effort } = shown({ ...codexTask, ...task }, cli, listed);
      return [model, effort];
    };
    expect(seen({})).toEqual(['p/own', '最高強度']);
    expect(seen({ model: 'p/own' })).toEqual(['p/own', '最高強度']);
    expect(seen({ model: 'p/other' })).toEqual(['p/other', '預設強度']);
    expect(seen({ model: 'p/other', effort: 'low' })).toEqual(['p/other', '低強度']);
    expect(seen({ model: 'p/listed' })).toEqual(['Listed', '中強度']);
    // A choice of its own, not the agent's model.
    expect(seen({ model: 'auto' })).toEqual(['預設模型', '預設強度']);
    // Claude Code is asked for its own model, says its full name, and keeps the effort.
    const claude: HostAgent = { ...codex, kind: 'claude_code', model: 'opus', effort: 'max' };
    expect(shown({ ...codexTask, model: 'claude-opus-5-6' }, claude)).toMatchObject({
      model: 'Opus 5.6',
      effort: '最高強度',
    });
  });

  it('leaves the effort out for a model that takes none, and says when reasoning is off', () => {
    expect(shown({ ...codexTask, model: 'gpt-5.5-mini' }, codex, options)).toEqual({
      model: 'GPT-5.5-Mini',
      effort: null,
      sentence: '模型：GPT-5.5-Mini',
      speed: null,
    });
    expect(shown({ ...codexTask, model: 'gpt-5.5-codex', effort: 'none' }, codex, options)).toEqual(
      {
        model: 'GPT-5.5-Codex',
        effort: '不推理',
        sentence: '模型：GPT-5.5-Codex，推理強度：不推理',
        speed: null,
      },
    );
  });

  it('says it in every language', async () => {
    await i18n.changeLanguage('en');
    expect(shown({ ...account, model: 'opus', effort: 'max' })).toMatchObject({
      model: 'Opus 6',
      effort: 'Max effort',
      sentence: 'Model: Opus 6, effort: Max',
    });
    expect(shown(account).model).toBe('Default model');
    await i18n.changeLanguage('zh-TW');
  });
});
