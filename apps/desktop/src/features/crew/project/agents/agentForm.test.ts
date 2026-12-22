import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { effortLabel } from '../../model/effortLabel';
import { kindLabel, monogram } from '../../people/agentKind';
import {
  agentProblems,
  defaultName,
  EMPTY_DRAFT,
  takenBy,
  toAgentUpdate,
  toNewAgent,
} from './agentForm';

const t = i18n.getFixedT('zh-TW');

describe('the agent form', () => {
  it('asks for a name, a full program path, and closed quotes', () => {
    expect(agentProblems(EMPTY_DRAFT)).toEqual({
      name: 'nameRequired',
      program: 'programAbsolute',
    });
    expect(
      agentProblems({
        ...EMPTY_DRAFT,
        kind: 'custom',
        name: 'x',
        program: 'C:\\tools\\a.exe',
        args: '"open',
      }),
    ).toEqual({ args: 'argsQuote' });
    expect(agentProblems({ ...EMPTY_DRAFT, name: 'x', program: 'codex' })).toEqual({
      program: 'programAbsolute',
    });
  });

  it('keeps arguments for custom commands only, and sends its old concurrency back as it was', () => {
    const draft = {
      ...EMPTY_DRAFT,
      kind: 'custom' as const,
      name: ' Aider ',
      program: '/usr/bin/aider',
      args: '--yes "--model x"',
      effort: 'high',
    };
    expect(toNewAgent(draft)).toEqual({
      name: 'Aider',
      kind: 'custom',
      cli: null,
      program: '/usr/bin/aider',
      args: ['--yes', '--model x'],
      model: null,
      effort: null,
      concurrency: 1,
      codexHome: null,
    });
    expect(toNewAgent({ ...draft, kind: 'codex' }).args).toEqual([]);
    const agent = { id: 'a1cx', name: 'Aider', kind: 'custom' as const, program: '/a', args: [] };
    expect(toAgentUpdate({ ...agent, concurrency: 12 }, draft)).toMatchObject({
      agent: 'a1cx',
      concurrency: 12,
    });
  });

  it('sends the ids the agent listed, and leaves both to agents it can’t ask', () => {
    const codex = { ...EMPTY_DRAFT, kind: 'codex' as const, name: 'C', program: '/bin/codex' };
    expect(toNewAgent({ ...codex, model: 'gpt-5.5', effort: 'ultra' })).toMatchObject({
      model: 'gpt-5.5',
      effort: 'ultra',
    });
    expect(toNewAgent({ ...codex, model: '', effort: '' })).toMatchObject({
      model: null,
      effort: null,
    });
    expect(
      toNewAgent({ ...codex, kind: 'claude_code', model: 'opus', effort: 'max' }),
    ).toMatchObject({ model: 'opus', effort: 'max' });
    expect(toNewAgent({ ...codex, kind: 'gemini', model: 'x', effort: 'high' })).toMatchObject({
      model: null,
      effort: null,
    });
    expect(effortLabel('xhigh', t)).toBe('極高');
    expect(effortLabel('turbo', t)).toBe('Turbo');
    expect(effortLabel('off', t)).toBe('關閉');
  });

  it('keeps a Codex home for Codex alone, which has to be a full path', () => {
    const codex = { ...EMPTY_DRAFT, kind: 'codex' as const, name: 'C', program: '/bin/codex' };
    expect(agentProblems({ ...codex, codexHome: 'work' })).toEqual({ codexHome: 'homeAbsolute' });
    expect(toNewAgent({ ...codex, codexHome: ' /Users/me/.codex-work ' })).toMatchObject({
      codexHome: '/Users/me/.codex-work',
    });
    expect(toNewAgent({ ...codex, codexHome: '  ' }).codexHome).toBeNull();
    expect(toNewAgent({ ...codex, kind: 'custom', codexHome: '/x' }).codexHome).toBeNull();
  });

  it('suggests a name that is not taken yet', () => {
    expect(defaultName({ kind: 'claude_code' }, [], t)).toBe('Claude Code（本機）');
    expect(defaultName({ kind: 'codex' }, ['Codex', 'Codex 2'], t)).toBe('Codex 3');
  });
});

describe('an agent CLI from the catalog', () => {
  const opencode = { kind: 'cli' as const, cli: { id: 'opencode', name: 'OpenCode' } };

  it('goes by its product’s own name in every language', () => {
    expect(kindLabel(opencode, t)).toBe('OpenCode');
    expect(kindLabel(opencode, i18n.getFixedT('ja'))).toBe('OpenCode');
    expect(kindLabel({ kind: 'cli' }, i18n.getFixedT('en'))).toBe('Agent CLI');
    expect(defaultName(opencode, ['OpenCode'], t)).toBe('OpenCode 2');
  });

  const draft = {
    ...EMPTY_DRAFT,
    kind: 'cli' as const,
    cli: 'opencode',
    name: 'OpenCode',
    program: '/opt/homebrew/bin/opencode',
    args: '--yolo',
    model: ' anthropic/claude-opus-5-6 ',
    effort: 'high',
  };

  it('is registered with its catalog id, its model and its effort, and never arguments', () => {
    expect(toNewAgent(draft)).toEqual({
      name: 'OpenCode',
      kind: 'cli',
      cli: 'opencode',
      program: '/opt/homebrew/bin/opencode',
      args: [],
      model: 'anthropic/claude-opus-5-6',
      effort: 'high',
      concurrency: 1,
      codexHome: null,
    });
    expect(toNewAgent({ ...draft, model: ' ', effort: '' })).toMatchObject({
      model: null,
      effort: null,
    });
    expect(toNewAgent({ ...draft, kind: 'codex' }).cli).toBeNull();
  });

  it('takes a typed model only as one plain name', () => {
    expect(agentProblems(draft)).toEqual({});
    expect(agentProblems({ ...draft, model: '' })).toEqual({});
    for (const model of ['--yolo', 'two words', 'a;b', '$(id)']) {
      expect(agentProblems({ ...draft, model })).toEqual({ model: 'modelInvalid' });
    }
    expect(agentProblems({ ...draft, kind: 'custom', args: '', model: '--yolo' })).toEqual({});
  });

  it('leaves out what its CLI does not take', () => {
    const cli = { id: 'example', name: 'Example' };
    const model = 'anthropic/claude-opus-5-6';
    const taken = (what: object, kept = draft) => {
      const { model, effort } = takenBy({ ...cli, ...what }, kept);
      return { model, effort };
    };
    expect(taken({})).toEqual({ model: '', effort: '' });
    expect(taken({ takesModel: true })).toEqual({ model, effort: '' });
    expect(taken({ efforts: ['high'] })).toEqual({ model: '', effort: 'high' });
    const together = { takesModel: true, efforts: ['high'], effortNeedsModel: true };
    expect(taken(together)).toEqual({ model, effort: 'high' });
    expect(taken(together, { ...draft, model: ' ' })).toEqual({ model: '', effort: '' });
    expect(takenBy(undefined, draft)).toBe(draft);
  });

  it('shows the first letter or digit of its name on its tile', () => {
    expect(monogram('OpenCode')).toBe('O');
    expect(monogram('  qwen code')).toBe('Q');
    expect(monogram('(1) agent')).toBe('1');
    expect(monogram('通義')).toBe('通');
    expect(monogram('')).toBe('·');
  });
});
