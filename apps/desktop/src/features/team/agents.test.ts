import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { ids } from '@/ipc/mock/fixtures';
import { sampleAgents, sampleJobs } from '@/ipc/mock/teamSamples';
import type { InstanceView, TeamJob } from '@/ipc/types';
import { kindLabel, monogram } from './agentKind';
import {
  agentProblems,
  defaultName,
  EMPTY_DRAFT,
  kindNote,
  runNote,
  toNewAgent,
} from './agents/agentForm';
import { accountOf, collaboratorKey, collaboratorNamed, collaboratorOf } from './collaborator';
import { effortLabel } from './effortLabel';
import { resumeCommand } from './resumeCommand';

const t = i18n.getFixedT('zh-TW');
const jobs = sampleJobs(Date.parse('2026-11-13T10:00:00Z'));
const job = (id: string) => jobs.find((candidate) => candidate.id === id) as TeamJob;
const instances = [{ instance: { id: ids.work, name: 'Work' } }] as InstanceView[];

describe('a task done by an agent on this computer', () => {
  it('names the agent and never needs an account for it', () => {
    const codex = job('ta2d4');
    expect(codex.helper).toBeUndefined();
    expect(collaboratorKey(codex)).toBe('agent:a1cx');
    expect(collaboratorOf(codex, instances, sampleAgents())).toMatchObject({
      kind: 'agent',
      name: 'Codex',
      agent: { kind: 'codex' },
    });
    // Removed since: the name the task kept is enough.
    expect(collaboratorOf(codex, instances, [])).toMatchObject({ kind: 'agent', name: 'Codex' });
    expect(accountOf(codex)).toBe(ids.clientA);
    expect(collaboratorNamed('codex', instances, sampleAgents())).toMatchObject({
      kind: 'agent',
      key: 'agent:a1cx',
    });
  });

  it('copies a resume command that runs in the worktree, quoted for the shell', () => {
    const codex = { ...job('ta2d4'), worktree: "/Users/me/it's here/wt" };
    expect(resumeCommand(codex, 'codex', false)).toBe(
      `cd '/Users/me/it'\\''s here/wt' && codex resume 0199a7c2-5f1e-7c3a-9d2b-4e6f8a1b2c3d`,
    );
    expect(resumeCommand(codex, 'claude_code', true)).toBe(
      "Set-Location -LiteralPath '/Users/me/it''s here/wt'; claude --resume 0199a7c2-5f1e-7c3a-9d2b-4e6f8a1b2c3d",
    );
    expect(resumeCommand(codex, 'gemini', false)).toBeNull();
    expect(resumeCommand({ ...codex, session: 'x; rm -rf ~' }, 'codex', false)).toBeNull();
    expect(resumeCommand({ ...codex, session: undefined }, 'codex', false)).toBeNull();
  });
});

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

  it('keeps arguments for custom commands only, and any concurrency from 1 up', () => {
    const draft = {
      ...EMPTY_DRAFT,
      kind: 'custom' as const,
      name: ' Aider ',
      program: '/usr/bin/aider',
      args: '--yes "--model x"',
      effort: 'high',
      concurrency: '12',
    };
    expect(toNewAgent(draft)).toEqual({
      name: 'Aider',
      kind: 'custom',
      cli: null,
      program: '/usr/bin/aider',
      args: ['--yes', '--model x'],
      model: null,
      effort: null,
      concurrency: 12,
    });
    expect(toNewAgent({ ...draft, kind: 'codex' }).args).toEqual([]);
    expect(agentProblems({ ...draft, concurrency: '0' })).toEqual({
      concurrency: 'concurrencyMin',
    });
    expect(agentProblems({ ...draft, concurrency: '' })).toEqual({ concurrency: 'concurrencyMin' });
    expect(agentProblems({ ...draft, concurrency: '1.5' })).toEqual({
      concurrency: 'concurrencyMin',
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
    expect(effortLabel('turbo', t)).toBe('turbo');
  });

  it('says the kind only when the name doesn’t, and sums up model and effort', () => {
    expect(kindNote('Codex', { kind: 'codex' }, t)).toBeUndefined();
    expect(kindNote('Codex 2', { kind: 'codex' }, t)).toBe('Codex');
    expect(runNote({ model: 'gpt-5.5-codex', effort: 'high' }, t)).toBe('gpt-5.5-codex · 高');
    expect(runNote({}, t)).toBe('');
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
    expect(kindNote('OpenCode', opencode, t)).toBeUndefined();
    expect(kindNote('Fast reviewer', opencode, t)).toBe('OpenCode');
    expect(defaultName(opencode, ['OpenCode'], t)).toBe('OpenCode 2');
  });

  it('is registered with its catalog id and never a model, effort or arguments', () => {
    const draft = {
      ...EMPTY_DRAFT,
      kind: 'cli' as const,
      cli: 'opencode',
      name: 'OpenCode',
      program: '/opt/homebrew/bin/opencode',
      args: '--yolo',
      model: 'x',
      effort: 'high',
    };
    expect(toNewAgent(draft)).toEqual({
      name: 'OpenCode',
      kind: 'cli',
      cli: 'opencode',
      program: '/opt/homebrew/bin/opencode',
      args: [],
      model: null,
      effort: null,
      concurrency: 1,
    });
    expect(toNewAgent({ ...draft, kind: 'codex' }).cli).toBeNull();
    expect(resumeCommand(job('ta2d4'), 'cli', false)).toBeNull();
  });

  it('shows the first letter or digit of its name on its tile', () => {
    expect(monogram('OpenCode')).toBe('O');
    expect(monogram('  qwen code')).toBe('Q');
    expect(monogram('(1) agent')).toBe('1');
    expect(monogram('通義')).toBe('通');
    expect(monogram('')).toBe('·');
  });
});
