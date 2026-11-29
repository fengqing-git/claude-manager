import { expect, test } from 'claude-code/testing';
import { bridge } from './bridge.ts';

const ENGINE = [{ id: 'engine', text: 'engine prompt', scope: 'shared' as const }];

function request(tools: string[]) {
  return {
    model: 'claude-opus-5-5',
    promptModel: 'claude-opus-5-5',
    surfaces: [],
    tools,
    outputStyle: null,
    traits: [],
  };
}

test('a request without the plan tool gets no plan guide', async ($, on) => {
  const view = bridge(on);
  let wasCalled = false;
  on('prompt.compose', () => {
    wasCalled = true;
    return { sections: ENGINE };
  });

  await view.open($);
  const { sections } = await $.prompt.compose(request(['Bash', 'Read']));

  expect(wasCalled).toBe(true);
  expect(sections.map((section) => section.id)).toEqual(['engine']);
  await view.close();
});

test('a request offering the plan tool gets the guide last', async ($, on) => {
  const view = bridge(on);
  on('prompt.compose', () => ({ sections: ENGINE }));

  await view.open($);
  const { sections } = await $.prompt.compose(request(['Bash', 'mcp__cm__update_plan']));

  expect(sections.map((section) => section.id)).toEqual(['engine', 'cm:plan']);
  expect(sections[1]?.scope).toBe('session');
  await view.close();
});

test('the plan tool shows its list in the view and needs no permission', async ($, on) => {
  const view = bridge(on);
  const items = [{ content: 'Write the tests', status: 'in_progress' }];

  await view.open($);
  const verdict = await $.tool.check({ tool: 'mcp__cm__update_plan', input: { items } });
  const result = await $.tool.call({ tool: 'mcp__cm__update_plan', items });

  expect(verdict.decision).toBe('allow');
  expect(result.isError).not.toBe(true);
  expect(await view.sent('plan')).toEqual([{ kind: 'plan', items }]);
  await view.close();
});

test('a session whose plan tool is refused is mirrored without it', async ($, on) => {
  const view = bridge(on, { toolsRefused: 'Plugins outside policy may not add tools.' });
  on('ui.log', () => ({ value: undefined }));
  on('prompt.compose', () => ({ sections: ENGINE }));
  on('tool.call', () => ({ result: {} }));

  await view.open($);
  const { sections } = await $.prompt.compose(request(['Bash', 'mcp__cm__update_plan']));
  await $.tool.call({ tool: 'Bash', command: 'ls' });

  expect(view.hello()?.protocol).toBe(2);
  expect(sections.map((section) => section.id)).toEqual(['engine']);
  expect(await view.sent('tool_end')).toHaveLength(1);
  await view.close();
});
