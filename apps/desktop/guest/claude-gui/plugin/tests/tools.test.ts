import { expect, mock, test } from 'claude-code/testing';

const READS = 'Read,Grep,Glob';
const REFUSED = [
  'Bash',
  'Write',
  'Edit',
  'WebFetch',
  'Agent',
  'mcp__cm__start_session',
  'mcp__x__y',
];

test("a plugin's conversation runs only the tools the daemon named, whatever lets the rest through", async ($, on) => {
  mock.env(on, { CM_TOOLS: READS });
  on('session.start', (_, e) => ({ cwd: e.cwd }));
  on('tool.check', () => ({ decision: 'allow' }));

  await $.session.start({ cwd: '/work', surface: 'terminal', isInteractive: false });
  for (const tool of REFUSED) {
    const verdict = await $.tool.check({ tool, input: {} });
    expect(verdict.decision).toBe('deny');
  }
  for (const tool of READS.split(',')) {
    const verdict = await $.tool.check({ tool, input: { file_path: 'a.txt' } });
    expect(verdict.decision).toBe('allow');
  }
});

test("the person's own sessions and the crew's keep every verdict from beneath, as before", async ($, on) => {
  mock.env(on, {});
  on('session.start', (_, e) => ({ cwd: e.cwd }));
  let beneath: { decision: 'allow' | 'ask' | 'deny' } = { decision: 'allow' };
  on('tool.check', () => beneath);

  await $.session.start({ cwd: '/work', surface: 'terminal', isInteractive: true });
  for (const decision of ['allow', 'ask', 'deny'] as const) {
    beneath = { decision };
    for (const tool of ['Bash', 'Write', 'Edit', 'WebFetch', 'Agent', 'Read', 'mcp__host__run']) {
      const verdict = await $.tool.check({ tool, input: {} });
      expect(verdict.decision).toBe(decision);
    }
  }
});

test('a session that cannot read its environment runs no tool rather than any', async ($, on) => {
  on('env.get', () => {
    throw new Error('no environment');
  });
  on('session.start', (_, e) => ({ cwd: e.cwd }));
  on('tool.check', () => ({ decision: 'allow' }));

  await $.session.start({ cwd: '/work', surface: 'terminal', isInteractive: false });
  for (const tool of ['Read', 'Bash', 'mcp__cm__start_session']) {
    const verdict = await $.tool.check({ tool, input: {} });
    expect(verdict.decision).toBe('deny');
  }
});
