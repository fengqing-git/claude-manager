import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { stepLine } from './stepLine';

const zh = i18n.getFixedT('zh-TW');
const en = i18n.getFixedT('en');

describe('the latest step of a task', () => {
  it('reads Claude Code’s own tools as the subagent steps do, the target kept as code', () => {
    expect(stepLine('Edit src/app.ts', zh)).toEqual({
      label: '正在編輯',
      detail: 'src/app.ts',
      after: '',
      isCode: true,
    });
    expect(stepLine('Bash cargo test -p auth', en)).toMatchObject({
      label: 'Running',
      detail: 'cargo test -p auth',
    });
    expect(stepLine('Agent Review the API', zh)).toMatchObject({
      label: '子代理',
      detail: 'Review the API',
      isCode: false,
    });
    expect(stepLine('TodoWrite', zh)).toMatchObject({ label: 'TodoWrite', detail: '' });
  });

  it('says what the host tools do on this computer, and names other servers plainly', () => {
    expect(stepLine('mcp__host__run sleep 45; echo "done, exit=$?"', zh)).toEqual({
      label: '在這台電腦執行',
      detail: 'sleep 45; echo "done, exit=$?"',
      after: '',
      isCode: true,
    });
    expect(stepLine('mcp__host__job_read', zh)).toMatchObject({
      label: '讀取背景工作輸出',
      detail: '',
    });
    expect(stepLine('mcp__host__ui_act Save', zh).label).toBe('操作介面元素');
    expect(stepLine('mcp__host__app_launch Safari', en).label).toBe('Work with an app');
    expect(stepLine('mcp__host__unknown_tool x', zh).label).toBe('host · unknown_tool');
    expect(stepLine('mcp__host__constructor', zh).label).toBe('host · constructor');
    expect(stepLine('mcp__figma__get_code node 1:2', zh)).toMatchObject({
      label: 'figma · get_code',
      detail: 'node 1:2',
    });
  });
});
