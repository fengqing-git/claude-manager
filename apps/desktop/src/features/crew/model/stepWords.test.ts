import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { stepWords } from './stepWords';

const t = i18n.t.bind(i18n);

beforeAll(async () => {
  await i18n.changeLanguage('zh-TW');
});

describe('what a member does, as the daemon tells it', () => {
  it.each([
    ['Read src/auth/oauth.rs', '正在讀取 oauth.rs'],
    ['Edit .../features/auth/SignIn.tsx', '正在編輯 SignIn.tsx'],
    ['Write docs/a plan.md', '正在建立 a plan.md'],
    ['NotebookEdit data/runs.ipynb', '正在編輯 runs.ipynb'],
    ['Grep refresh\\(', '正在搜尋 refresh\\('],
    ['Glob src/**/*.tsx', '正在尋找 src/**/*.tsx'],
    ['WebFetch https://example.com/a/b', '正在開啟 example.com'],
    ['WebSearch oauth refresh', '正在查詢 oauth refresh'],
    ['Agent 找出呼叫的地方', '找出呼叫的地方'],
    ['mcp__host__run cargo test', '正在電腦上執行 cargo test'],
    ['mcp__host__job_read', '等背景指令跑完'],
    ['mcp__host__job_signal', '正在叫停背景指令'],
    ['mcp__task__job pnpm test', '正在執行 pnpm test'],
    ['mcp__task__wait', '正在設定要等的事'],
    ['mcp__task__note', '正在記一筆'],
    ['mcp__task__report', '正在回報'],
    ['mcp__cm__start_session', '正在開一段子對話'],
  ])('%s: 「%s」', (step, words) => {
    expect(stepWords(step, t)).toBe(words);
  });

  it.each([
    ['mcp__task__ask', '正在提問'],
    ['mcp__task__board', '正在使用討論板'],
    ['mcp__task__job', '正在處理背景作業'],
  ])('%s says no more than is known', (step, words) => {
    expect(stepWords(step, t)).toBe(words);
  });

  it('keeps quiet about what the conversation has no line for', () => {
    expect(stepWords('', t)).toBe('');
    expect(stepWords('TodoWrite', t)).toBe('');
    expect(stepWords('ToolSearch select:Read', t)).toBe('');
  });

  it('names a tool nobody here knows, and leaves other words alone', () => {
    expect(stepWords('mcp__weather__today', t)).toBe('正在使用 weather · today');
    for (const words of ['cargo test -p auth', 'SignIn.tsx', 'constructor', '讀取 oauth.rs']) {
      expect(stepWords(words, t)).toBeNull();
    }
  });
});

describe('in every language', () => {
  afterAll(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it.each(['zh-CN', 'zh-TW', 'en', 'ja'])(
    '%s never shows a member’s own tools by name',
    async (language) => {
      await i18n.changeLanguage(language);
      const tools = ['ask', 'board', 'job', 'wait', 'note', 'report', 'machines'];
      for (const tool of tools) {
        const words = stepWords(`mcp__task__${tool}`, i18n.t.bind(i18n));
        expect(words).toBeTruthy();
        expect(words).not.toMatch(/mcp|task ·|crew\.|chat\./);
      }
    },
  );
});
