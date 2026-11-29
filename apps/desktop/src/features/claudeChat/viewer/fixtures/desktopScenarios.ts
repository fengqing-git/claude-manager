// What only the desktop shows, and the tasks panel: the plugin's events into the app's own
// reducer, and `chat.desktop` frames as the engine's `desktop()` and `tasks()` give them.
import { clearViewTasks, dismissViewSuggestion, showViewPane } from '../viewState';
import { iso, START_MS as T } from './daemonLog';
import { ended, toolBody, toolEnd, toolStart, turnStart, user, userBody } from './messages';
import type { Scenario } from './turnScenarios';

export const desktop: Scenario = {
  name: 'shows usage, context, servers, the plan, commands, modes, Ultracode and the rest',
  play(p) {
    const rateLimits = [{ kind: 'five_hour', percentUsed: 12, resetsAt: '2026-11-21T10:00:00Z' }];
    p.event(
      {
        kind: 'usage',
        usage: {
          contextTokens: 1000,
          contextWindow: 200000,
          contextPercent: 0.5,
          rateLimits,
          costUsd: null,
        },
      },
      {
        kind: 'context',
        model: 'claude-opus-5-5',
        total: 5000,
        max: 200000,
        percent: 2.5,
        categories: [{ name: 'System prompt', tokens: 3000, kind: 'system' }],
      },
      {
        kind: 'mcp',
        servers: [
          {
            name: 'github',
            status: 'needs_auth',
            source: 'user',
            tools: null,
            error: 'Sign in first',
          },
          { name: 'docs', status: 'connected', source: 'cm', tools: 4, error: '' },
        ],
      },
      {
        kind: 'plan',
        items: [
          { content: 'Read', status: 'completed' },
          { content: 'Write', status: 'in_progress' },
          { content: 'Test', status: 'pending' },
        ],
      },
      { kind: 'commands', list: [{ name: 'compact', description: 'Compact the conversation' }] },
      {
        kind: 'modes',
        fast: true,
        outputStyle: 'Concise',
        outputStyles: ['default', 'Concise'],
        isStyleListComplete: true,
        isStyleLocked: false,
      },
      { kind: 'ultracode', isOn: true, text: 'Ultracode is on' },
      { kind: 'company_announcements', texts: ['Welcome to Acme'], isFromOrganization: true },
      { kind: 'cwd', cwd: '/home/u/work' },
      { kind: 'suggestion', text: 'Run the tests' },
      { kind: 'attention', reason: 'question', message: 'Pick a region', skipped: true },
    );
    p.app((state) => ({ ...state, isUltracode: true }));
    p.desktop({
      org: { usesPluginDir: true, pluginVersion: '0.1.3', tier: 'user', hasSkippedPrompt: true },
      usage: { contextTokens: 1000, contextWindow: 200000, contextPercent: 0.5, rateLimits },
      context: {
        total: 5000,
        max: 200000,
        percent: 2.5,
        categories: [{ name: 'System prompt', tokens: 3000, kind: 'system' }],
      },
      mcpServers: [
        { name: 'github', status: 'needsAuth', source: 'user', error: 'Sign in first' },
        { name: 'docs', status: 'connected', source: 'cm', tools: 4, error: '' },
      ],
      plan: [
        { content: 'Read', status: 'completed' },
        { content: 'Write', status: 'inProgress' },
        { content: 'Test', status: 'pending' },
      ],
      commands: [{ name: 'compact', description: 'Compact the conversation' }],
      suggestion: 'Run the tests',
      sessionCwd: '/home/u/work',
      modes: {
        isFast: true,
        isSwitchingFast: false,
        outputStyle: 'Concise',
        outputStyles: ['default', 'Concise'],
        isStyleListComplete: true,
        isStyleLocked: false,
        isSwitchingStyle: false,
      },
      ultracode: {
        isOn: true,
        isSwitching: false,
        unanswered: 0,
        reply: { serial: 1, isOn: true, text: 'Ultracode is on', isAwaited: false },
      },
      announcements: { texts: ['Welcome to Acme'], isFromOrganization: true },
      attention: { reason: 'question', message: 'Pick a region' },
    });
    p.check('what only the desktop shows');

    p.app((state) => ({ ...state, suggestion: null, pane: 'terminal', attention: null }));
    p.screen((view) => showViewPane(dismissViewSuggestion(view, 'Run the tests'), 'terminal'));
    p.check('the suggestion dismissed, and the terminal shown');
  },
};

export const tasks: Scenario = {
  name: 'runs a background command and a subagent, and clears them from the panel',
  play(p) {
    const { log } = p;
    p.at(T + 100).event(user('Start the server and look around'));
    log.add('user-1', userBody('Start the server and look around'));
    p.at(T + 200).event(turnStart('t1'));
    log.setStatus({ state: 'replying', turnStartedAt: iso(T + 200) });

    const server = { command: 'npm run dev', run_in_background: true, description: 'Dev server' };
    const shell = {
      id: 'bg1',
      kind: 'shell' as const,
      title: 'Dev server',
      detail: '',
      command: 'npm run dev',
      state: 'running' as const,
      isBackground: true,
      startedAt: iso(T + 300),
      steps: [],
      stepCount: 0,
      summary: '',
      result: '',
      isHandedBack: false,
    };
    p.at(T + 300).event(toolStart('bg1', 'Bash', server));
    log.add('bg1', toolBody('bg1', 'Bash', 'command', server, 'npm run dev'));
    p.desktop({ tasks: [shell] });
    const started = 'Command running in background with ID: b1';
    p.at(T + 400).event(toolEnd('bg1', { text: started, task: { id: 'b1', name: 'npm run dev' } }));
    log.change('bg1', (body) => ended(body, { output: started }));
    p.desktop({ tasks: [{ ...shell, cliId: 'b1' }] });

    const look = {
      description: 'Find usages',
      subagent_type: 'explorer',
      prompt: 'Find every caller',
    };
    const agent = {
      id: 'ag1',
      kind: 'agent' as const,
      title: 'Find usages',
      detail: 'explorer',
      command: '',
      state: 'running' as const,
      isBackground: false,
      startedAt: iso(T + 500),
      steps: [],
      stepCount: 0,
      summary: '',
      result: '',
      isHandedBack: false,
    };
    p.at(T + 500).event(toolStart('ag1', 'Agent', look));
    log.add('ag1', toolBody('ag1', 'Agent', 'agent', look, 'Find usages', 'bg1'));
    p.at(T + 600).event({
      kind: 'agent_start',
      tool: 'ag1',
      agent: 'A1',
      description: 'Find usages',
      type: 'explorer',
      isBackground: false,
    });
    p.at(T + 700).event(toolStart('s1', 'Grep', { pattern: 'parse(' }, 'A1'));
    p.at(T + 800).event(toolEnd('s1', { text: '3 matches', agent: 'A1' }));
    p.at(T + 900).event({
      kind: 'agent_end',
      agent: 'A1',
      reason: 'answer',
      answer: 'Three callers',
    });
    const step = {
      id: 's1',
      tool: 'Grep',
      input: { pattern: 'parse(' },
      state: 'done' as const,
      output: '3 matches',
      startedAt: iso(T + 700),
      isBlocked: false,
      endedAt: iso(T + 800),
    };
    const agentDone = {
      ...agent,
      cliId: 'A1',
      state: 'done' as const,
      endedAt: iso(T + 900),
      steps: [step],
      stepCount: 1,
      result: 'Three callers',
    };
    p.desktop({ tasks: [{ ...shell, cliId: 'b1' }, agentDone] });
    p.at(T + 1000).event(toolEnd('ag1', { text: 'Three callers' }));
    log.change('ag1', (body) => ended(body, { output: 'Three callers' }));

    p.at(T + 1100).event({
      kind: 'task_end',
      task: 'b1',
      tool: null,
      status: 'completed',
      summary: 'npm run dev exited',
      result: 'Server stopped',
    });
    log.add('task-result-bg1', {
      kind: 'taskResult',
      task: 'bg1',
      title: 'Dev server',
      state: 'done',
      summary: 'npm run dev exited',
    });
    const shellDone = {
      ...shell,
      cliId: 'b1',
      state: 'done' as const,
      endedAt: iso(T + 1100),
      summary: 'npm run dev exited',
      result: 'Server stopped',
    };
    p.desktop({ tasks: [shellDone, agentDone] });
    p.check('the tasks and the row of the one that ended');

    p.app((state) => ({
      ...state,
      tasks: state.tasks.map((task) =>
        task.state === 'running' ? task : { ...task, isCleared: true },
      ),
    }));
    p.screen((view) => clearViewTasks(view, ['bg1', 'ag1']));
    p.check('cleared from the panel');
  },
};

export const DESKTOP_SCENARIOS: readonly Scenario[] = [desktop, tasks];
