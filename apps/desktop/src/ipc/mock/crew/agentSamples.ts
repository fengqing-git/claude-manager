import type {
  AgentOptions,
  AgentTier,
  DetectedHostAgent,
  HostAgent,
  HostAgentKind,
} from '../../types';
import { HOME } from '../fixtures';
import { catalogCli } from './agentCatalog';

/**
 * The agents on this computer: Codex ready to work, Claude Code with its program missing, a
 * custom Aider, Goose from the catalog, Gemini, Antigravity, and Qoder from the catalog.
 */
export function sampleAgents(): HostAgent[] {
  return [
    {
      id: 'a1cx',
      name: 'Codex',
      kind: 'codex',
      program: `${HOME}/.local/bin/codex`,
      args: [],
      model: 'gpt-5.5-codex',
      effort: 'high',
      concurrency: 2,
      version: 'codex-cli 0.98.0',
    },
    {
      id: 'a2cl',
      name: 'Claude Code（本機）',
      kind: 'claude_code',
      program: '/usr/local/bin/claude',
      args: [],
      model: 'opus',
      concurrency: 1,
      problem: '找不到 /usr/local/bin/claude：程式可能被移走或還沒安裝。',
    },
    {
      id: 'a3ai',
      name: '本機 Aider（長上下文實驗設定，比較慢但比較仔細）',
      kind: 'custom',
      program: `${HOME}/.local/share/pipx/venvs/aider-chat/bin/aider`,
      args: ['--yes-always', '--no-auto-commits'],
      concurrency: 1,
      version: 'aider 0.86.1',
    },
    {
      id: 'a4gs',
      name: 'Goose',
      kind: 'cli',
      cli: catalogCli('goose'),
      program: '/opt/homebrew/bin/goose',
      args: [],
      concurrency: 1,
      version: '1.52.0',
    },
    {
      id: 'a5gm',
      name: 'Gemini',
      kind: 'gemini',
      program: '/opt/homebrew/bin/gemini',
      args: [],
      model: 'gemini-3.8-flash-high',
      concurrency: 2,
      version: '0.21.0',
    },
    {
      id: 'a6ag',
      name: 'Antigravity',
      kind: 'antigravity',
      program: `${HOME}/.local/bin/agy`,
      args: [],
      concurrency: 1,
      version: '1.5.8',
    },
    {
      id: 'a7qd',
      name: 'Qoder',
      kind: 'cli',
      cli: catalogCli('qoder'),
      program: '/opt/homebrew/bin/qodercli',
      args: [],
      concurrency: 1,
      version: '0.3.2',
    },
  ];
}

/** What `team.detectAgents` finds on PATH: the adapters' programs, then catalog CLIs. */
export function sampleDetected(): DetectedHostAgent[] {
  const cli = (id: string, program: string, version: string): DetectedHostAgent => ({
    kind: 'cli',
    cli: catalogCli(id),
    program,
    version,
  });
  return [
    { kind: 'codex', program: `${HOME}/.local/bin/codex`, version: 'codex-cli 0.98.0' },
    {
      kind: 'claude_code',
      program: `${HOME}/.claude/local/claude`,
      version: '2.1.318 (Claude Code)',
    },
    { kind: 'gemini', program: '/opt/homebrew/bin/gemini', version: '0.21.0' },
    { kind: 'antigravity', program: `${HOME}/.local/bin/agy`, version: '1.5.8' },
    cli('deepseek-harness', `${HOME}/.local/bin/dsh`, '0.2.2-rc.1'),
    cli('goose', '/opt/homebrew/bin/goose', '1.52.0'),
    cli('hermes', `${HOME}/.local/bin/hermes`, 'Hermes Agent v0.22.2 (2026.9.24) · stable'),
    cli('opencode', '/opt/homebrew/bin/opencode', '1.18.30'),
    cli('pi', `${HOME}/.local/bin/pi`, '1.5.0'),
  ];
}

const CODEX_FAST: AgentTier = {
  id: 'priority',
  label: 'Fast',
  description: '1.5x speed, increased usage',
};

const CODEX_ULTRAFAST: AgentTier = {
  id: 'ultrafast',
  label: 'Ultrafast',
  description: 'The fastest available responses for latency-sensitive work.',
};

const CODEX_MODELS: AgentOptions['models'] = [
  {
    id: 'gpt-5.5-codex',
    label: 'GPT-5.5-Codex',
    description: 'Optimized for coding tasks with many tools.',
    efforts: ['low', 'medium', 'high', 'xhigh'],
    defaultEffort: 'medium',
    tiers: [CODEX_FAST, CODEX_ULTRAFAST],
    isDefault: true,
  },
  {
    id: 'gpt-5.5',
    label: 'GPT-5.5',
    description: 'Broad world knowledge with strong general reasoning.',
    efforts: ['minimal', 'low', 'medium', 'high', 'xhigh', 'ultra'],
    defaultEffort: 'medium',
    tiers: [CODEX_FAST],
    isDefault: false,
  },
  {
    id: 'gpt-5.5-codex-mini',
    label: 'GPT-5.5-Codex-Mini',
    description: 'Cheaper, faster, less capable.',
    efforts: ['medium', 'high'],
    defaultEffort: 'medium',
    isDefault: false,
  },
];

const AGY_EFFORTS = ['low', 'medium', 'high', 'xhigh', 'max'];

/** As `agy models` lists them; every model takes the efforts `--effort` names. */
const AGY_MODELS: AgentOptions['models'] = (
  [
    ['gemini-3.8-flash-high', 'Gemini 3.8 Flash (High)'],
    ['gemini-3.8-flash-low', 'Gemini 3.8 Flash (Low)'],
    ['claude-sonnet-4-6', 'Claude Sonnet 4.6 (Thinking)'],
    ['claude-opus-4-6-thinking', 'Claude Opus 4.6 (Thinking)'],
  ] as const
).map(([id, label]) => ({ id, label, efforts: AGY_EFFORTS, isDefault: false }));

/** As OpenCode lists them: a provider before each name, and efforts where the model has any. */
const CLI_MODELS: AgentOptions['models'] = (
  [
    ['opencode/big-pickle', []],
    ['opencode/grok-code', []],
    ['anthropic/claude-opus-5-6', ['low', 'medium', 'high', 'xhigh', 'max']],
    ['anthropic/claude-sonnet-5-6', ['low', 'medium', 'high', 'xhigh', 'max']],
    ['anthropic/claude-haiku-5-5', ['high', 'max']],
    ['openai/gpt-5.5', ['minimal', 'low', 'medium', 'high', 'xhigh']],
    ['openai/gpt-5.5-codex', ['low', 'medium', 'high', 'xhigh']],
    ['openrouter/deepseek/deepseek-v4:free', []],
    ['openrouter/qwen/qwen3-coder-next', []],
    ['openrouter/z-ai/glm-5', []],
  ] as const
).map(([id, efforts]) => ({ id, label: id, efforts: [...efforts], isDefault: false }));

const CLAUDE_MODELS: AgentOptions['models'] = [
  {
    id: 'default',
    label: 'Default',
    description: 'Opus 5.6, or Sonnet 5.6 when the plan’s limit is near',
    efforts: ['low', 'medium', 'high', 'xhigh', 'max'],
    defaultEffort: 'high',
    isDefault: true,
  },
  {
    id: 'opus',
    label: 'Opus',
    description: 'Opus 5.6 for the hardest work',
    efforts: ['low', 'medium', 'high', 'xhigh', 'max'],
    defaultEffort: 'high',
    isDefault: false,
  },
  {
    id: 'sonnet',
    label: 'Sonnet',
    description: 'Sonnet 5.6 for everyday tasks',
    efforts: ['low', 'medium', 'high', 'xhigh', 'max'],
    defaultEffort: 'medium',
    isDefault: false,
  },
  {
    id: 'haiku',
    label: 'Haiku',
    description: 'Haiku 5 for quick answers',
    efforts: [],
    isDefault: false,
  },
];

/** What `team.agentOptions` reads from a sample program; a missing one cannot be asked. */
export function sampleAgentOptions(
  kind: HostAgentKind,
  program: string,
  cli?: string,
): AgentOptions {
  if (program === '/usr/local/bin/claude' || program.includes('missing')) {
    return { models: [], problem: `無法啟動 ${program}：找不到這個檔案。` };
  }
  if (cli && catalogCli(cli).listsModels) return { models: structuredClone(CLI_MODELS) };
  if (kind === 'codex') return { models: structuredClone(CODEX_MODELS) };
  if (kind === 'claude_code') return { models: structuredClone(CLAUDE_MODELS) };
  if (kind === 'antigravity') return { models: structuredClone(AGY_MODELS) };
  return { models: [] };
}
