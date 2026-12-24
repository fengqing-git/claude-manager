import { beforeEach, describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import type { ToolItem } from '../chatModel';
import { type Stretch, splitStretches } from '../runs/stretches';
import { singleDetail, stretchTitle } from '../runs/stretchWords';
import { toolTitle } from '../toolActivity';

const t = i18n.t.bind(i18n);

const host = (name: string, input: object, output = '', state: ToolItem['state'] = 'done') =>
  ({ kind: 'tool', id: name, tool: `mcp__host__${name}`, input, output, state }) satisfies ToolItem;

const start = host('job_start', { command: 'cargo test' }, 'started job j7 (pid 1)');
const stop = (state?: ToolItem['state']) =>
  host('job_signal', { job: 'j7', signal: 'terminate' }, 'signal sent to j7', state);
const type = (text: string) => host('job_write', { job: 'j7', text }, 'written');

/** The line of the last call: its words, and what stands beside them. */
function told(...calls: ToolItem[]) {
  const last = splitStretches(calls).at(-1) as Stretch;
  const title = stretchTitle(last, t);
  return [title, singleDetail(last, title, t).text];
}

describe('what Claude does with a command it left in the background', () => {
  beforeEach(async () => {
    await i18n.changeLanguage('zh-TW');
  });

  it('is told by the name of the command, and by no id or word of the tool', () => {
    expect(told(start, stop())).toEqual(['叫停了 cargo test', '']);
    expect(told(start, stop('running'))).toEqual(['正在叫停 cargo test', '']);
    expect(told(start, stop('error'))).toEqual(['沒能叫停 cargo test', '']);
    expect(told(start, type('y\nn'))).toEqual(['對 cargo test 輸入了內容', 'y']);
  });

  it('is told without a name where nobody has it, as in the steps of a subagent', () => {
    expect(told(stop())).toEqual(['叫停了背景指令', '']);
    expect(told(type(''))).toEqual(['對背景指令輸入了內容', '']);
    expect(toolTitle(stop(), false, t)).toBe('叫停了背景指令');
    expect(toolTitle(type('y'), true, t)).toBe('正在對背景指令輸入內容');
  });

  it('says that one or all were asked after, without the words of the tool', () => {
    const read = host('job_read', { job: 'j7' }, 'job j7: running');
    expect(toolTitle(read, true, t)).toBe('等背景指令跑完');
    expect(toolTitle(host('job_list', {}), false, t)).toBe('看了背景指令');
    expect(toolTitle(host('build_queue', {}), false, t)).toBe('看了編譯排隊');
  });

  it.each(LANGUAGES)('says so in %s', async (language) => {
    await i18n.changeLanguage(language);
    const states = ['running', 'done', 'error'] as const;
    const said = states.flatMap((state) => [
      ...told(start, stop(state)),
      ...told({ ...type(''), state }),
    ]);
    expect(new Set(said).size).toBe(7);
    for (const words of said) expect(words).not.toMatch(/host|job|j7|terminate|chat\./);
  });
});
