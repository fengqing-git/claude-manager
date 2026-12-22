import { describe, expect, it } from 'vitest';
import type { AgentCli, AgentModel, HostAgent } from '@/ipc/types';
import {
  areUsual,
  askedOf,
  cliEfforts,
  findModels,
  isCliModel,
  listsModels,
  takesEffort,
} from './cliModel';

const model = (id: string, label = id, efforts: string[] = []): AgentModel => ({
  id,
  label,
  efforts,
  isDefault: false,
});

const agent = (cli: AgentCli): HostAgent => ({
  id: 'a9oc',
  name: cli.name,
  kind: 'cli',
  cli,
  program: '/opt/homebrew/bin/example',
  args: [],
  concurrency: 1,
});

describe('a model typed for an agent CLI', () => {
  it('is one plain word that no program takes for an option', () => {
    for (const id of [
      'gpt-5.5',
      'anthropic/claude-opus-5-6',
      'openrouter/z-ai/glm-5:free',
      'claude-opus-5-6[1m]',
      'us.anthropic.claude-opus-5-6@20261101',
      'a'.repeat(128),
    ]) {
      expect(isCliModel(id), id).toBe(true);
    }
    for (const id of [
      '',
      '-m',
      '--yolo',
      '/etc/passwd',
      'a b',
      'a;b',
      'a$(b)',
      'a`b`',
      'a"b',
      'a\nb',
      'a\n',
      '模型',
      'a'.repeat(129),
    ]) {
      expect(isCliModel(id), JSON.stringify(id)).toBe(false);
    }
  });
});

describe('what an agent CLI is asked for', () => {
  it('names the CLI, which alone says how its models are listed', () => {
    const opencode = agent({ id: 'opencode', name: 'OpenCode', listsModels: true });
    expect(askedOf(opencode)).toEqual({
      kind: 'cli',
      cli: 'opencode',
      program: '/opt/homebrew/bin/example',
      codexHome: undefined,
    });
    expect(listsModels(opencode)).toBe(true);
    expect(listsModels(agent({ id: 'vibe', name: 'Mistral Vibe', takesModel: true }))).toBe(false);
    expect(listsModels({ ...opencode, kind: 'codex', cli: undefined })).toBe(true);
    expect(listsModels(undefined)).toBe(false);
  });
});

describe('the efforts of an agent CLI', () => {
  const models = [model('a/big', 'Big', ['low', 'high']), model('a/small')];

  const cli: AgentCli = { id: 'x', name: 'X', takesModel: true, efforts: ['low', 'high', 'max'] };

  it('are those the list says of a model, or else all the CLI takes', () => {
    expect(cliEfforts(cli, models, 'a/big')).toEqual(['low', 'high']);
    expect(cliEfforts(cli, models, 'a/small')).toEqual([]);
    expect(cliEfforts(cli, models, 'typed')).toEqual(['low', 'high', 'max']);
    expect(cliEfforts(cli, models, '')).toEqual(['low', 'high', 'max']);
    expect(takesEffort(cli)).toBe(true);
    expect(takesEffort({ id: 'z', name: 'Z', takesModel: true, listsModels: true })).toBe(false);
  });

  it('are only the usual ones unless they are a model’s own', () => {
    expect(areUsual(cli, cliEfforts(cli, models, 'typed'))).toBe(true);
    expect(areUsual(cli, cliEfforts(cli, models, 'a/big'))).toBe(false);
    expect(areUsual(cli, ['low', 'high', 'ultra'])).toBe(false);
  });

  it('wait for a model where the CLI takes the two together', () => {
    const together = { ...cli, effortNeedsModel: true };
    expect(cliEfforts(together, models, '')).toEqual([]);
    expect(cliEfforts(together, models, 'typed')).toEqual(['low', 'high', 'max']);
  });
});

describe('finding a model', () => {
  const models = [
    model('openrouter/z-ai/glm-5', 'GLM 5'),
    model('zai/glm-5-flash', 'GLM 5 Flash'),
    model('zai/glm-5', 'GLM 5'),
  ];
  const ids = (typed: string) => findModels(models, typed).shown.map(({ id }) => id);

  it('takes words of the name or the id in any order, and all of them for none', () => {
    expect(ids('')).toHaveLength(3);
    expect(ids('flash glm')).toEqual(['zai/glm-5-flash']);
    expect(ids('ZAI')).toEqual(['zai/glm-5-flash', 'zai/glm-5']);
    expect(ids('nothing')).toEqual([]);
  });

  it('puts the one called exactly so first', () => {
    expect(ids(' zai/glm-5 ')).toEqual(['zai/glm-5', 'zai/glm-5-flash']);
  });

  it('draws only so many and says how many more there are', () => {
    const many = Array.from({ length: 260 }, (_, index) => model(`p/m-${index}`));
    const found = findModels(many, 'm');
    expect(found.shown).toHaveLength(200);
    expect(found.more).toBe(60);
    expect(findModels(many, 'm-259')).toMatchObject({ more: 0 });
  });
});
