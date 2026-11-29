import type { AgentSpawnInput } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const SPAWN: AgentSpawnInput = {
  tool_use_id: 'u1',
  prompt: 'Look through the parser.',
  description: 'Read the parser',
  subagentType: 'Explore',
  provider: { plugin: 'engine', tier: 'core' },
  parentModel: 'claude-opus-5-5',
  permissionMode: 'default',
  background: true,
  fork: false,
};

test('a subagent the main loop starts is announced with no parent', async ($, on) => {
  const view = bridge(on);
  on('agent.spawn', () => ({ model: 'claude-opus-5-5', agentId: 'a1' }));

  await view.open($);
  await $.agent.spawn(SPAWN);

  expect(await view.sent('agent_start')).toEqual([
    {
      kind: 'agent_start',
      tool: 'u1',
      agent: 'a1',
      description: 'Read the parser',
      type: 'Explore',
      isBackground: true,
      parent: null,
    },
  ]);
  await view.close();
});

test('a subagent another subagent starts names the agent that started it', async ($, on) => {
  const view = bridge(on);
  let spawned = 0;
  on('agent.spawn', () => {
    spawned += 1;
    return { model: 'claude-opus-5-5', agentId: `a${spawned}` };
  });

  await view.open($);
  await $.agent.spawn(SPAWN);
  await $.agent.spawn({
    ...SPAWN,
    tool_use_id: 'u2',
    description: 'Read the lexer',
    parentAgentId: 'a1',
  });

  const started = (await view.sent('agent_start')) as { agent: string; parent: unknown }[];
  expect(started.map(({ agent, parent }) => ({ agent, parent }))).toEqual([
    { agent: 'a1', parent: null },
    { agent: 'a2', parent: 'a1' },
  ]);
  await view.close();
});
