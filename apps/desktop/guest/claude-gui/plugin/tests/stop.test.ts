import type { EngineInterface, On, ToolCallResult } from 'claude-code';
import { expect, test } from 'claude-code/testing';
import { isOwnStop, stopTask } from '../hooks/tasks.ts';
import { bridge } from './bridge.ts';

const STOPPED = {
  message: 'Successfully stopped task: bash_7 (npm run build)',
  task_id: 'bash_7',
  task_type: 'local_bash',
  command: 'npm run build',
};
const STOP = { type: 'stop_task', requestId: 's-1', task: 'bash_7' };

/** The CLI's TaskStop beneath the plugin: each call it got, and what it answers next. */
function taskStop(on: On, view: ReturnType<typeof bridge>, holdMs = 0) {
  const calls: Record<string, unknown>[] = [];
  let answer: ToolCallResult = { result: STOPPED, text: STOPPED.message };
  on('tool.call', { tool: 'TaskStop' }, async (_, e) => {
    calls.push(e);
    // The first stop takes a while; any after it is answered at once.
    if (calls.length === 1 && holdMs > 0) await view.clock.sleep(holdMs);
    return answer;
  });
  return {
    calls,
    answer: (next: ToolCallResult) => {
      answer = next;
    },
  };
}

test('a stop that succeeds is told as stopped, and is no call of the conversation', async ($, on) => {
  const view = bridge(on);
  const tool = taskStop(on, view);

  await view.open($);
  await view.command(STOP);

  expect(await view.sent('task_stop')).toEqual([
    { kind: 'task_stop', requestId: 's-1', task: 'bash_7', ok: true, text: STOPPED.message },
  ]);
  expect(await view.sent('tool_start', 'tool_end')).toEqual([]);
  expect(tool.calls).toEqual([expect.objectContaining({ tool: 'TaskStop', task_id: 'bash_7' })]);
  await view.close();
});

test('a stop that is denied, or that the tool fails, is told with its words', async ($, on) => {
  const view = bridge(on);
  const tool = taskStop(on, view);

  await view.open($);
  tool.answer({ deny: 'Stopping tasks is not allowed here.' });
  await view.command(STOP);
  tool.answer({ result: STOPPED, text: 'No task found with ID: bash_7', isError: true });
  await view.command({ ...STOP, requestId: 's-2' });

  expect(await view.sent('task_stop')).toEqual([
    {
      kind: 'task_stop',
      requestId: 's-1',
      task: 'bash_7',
      ok: false,
      text: 'Stopping tasks is not allowed here.',
    },
    {
      kind: 'task_stop',
      requestId: 's-2',
      task: 'bash_7',
      ok: false,
      text: 'No task found with ID: bash_7',
    },
  ]);
  expect(await view.sent('tool_start', 'tool_end')).toEqual([]);
  await view.close();
});

test('a stop whose call fails is told with the error, cut to 300 characters', async ($, on) => {
  // No tool answers `TaskStop` beneath, so the plugin's call rejects.
  const view = bridge(on);

  await view.open($);
  await view.command(STOP);
  const [stopped] = await view.sent('task_stop');

  expect(stopped).toMatchObject({ kind: 'task_stop', requestId: 's-1', task: 'bash_7', ok: false });
  expect(typeof stopped?.text).toBe('string');
  expect(String(stopped?.text).length).toBeGreaterThan(0);
  expect(String(stopped?.text).length).toBeLessThanOrEqual(300);
  await view.close();
});

test('a long answer is cut to 300 characters', async ($, on) => {
  const view = bridge(on);
  const tool = taskStop(on, view);
  tool.answer({ result: STOPPED, text: 'x'.repeat(400) });

  await view.open($);
  await view.command(STOP);

  expect((await view.sent('task_stop'))[0]?.text).toBe('x'.repeat(300));
  await view.close();
});

test('the model’s own TaskStop is mirrored, even while the view stops the same task', async ($, on) => {
  const view = bridge(on);
  const tool = taskStop(on, view, 5_000);

  await view.open($);
  await view.command(STOP);
  // The view's stop is still under way when the model stops the task itself.
  const ran = await $.tool.call({ tool: 'TaskStop', task_id: 'bash_7' });
  await view.clock.advance(5_000);

  expect(ran.isError).not.toBe(true);
  expect(tool.calls).toHaveLength(2);
  const mirrored = await view.sent('tool_start', 'tool_end');
  expect(mirrored.map((event) => event.kind)).toEqual(['tool_start', 'tool_end']);
  expect(mirrored[0]).toMatchObject({ tool: 'TaskStop', input: { task_id: 'bash_7' } });
  expect(await view.sent('task_stop')).toEqual([expect.objectContaining({ ok: true })]);
  await view.close();
});

test('only the plugin’s own stop of a task it is stopping passes its hook unmirrored', async () => {
  // The kit runs none of the plugin's own hooks on its own call, so the check is asked directly,
  // of a stop held open by a session that never answers.
  let answer: (result: ToolCallResult) => void = () => {};
  const session = {
    tool: {
      call: () =>
        new Promise<ToolCallResult>((resolve) => {
          answer = resolve;
        }),
    },
  } as unknown as EngineInterface;
  const input = { task_id: 'bash_7' };

  expect(isOwnStop('TaskStop', input, 'cm', 'cm')).toBe(false);
  const stopping = stopTask(session, 's-1', 'bash_7');
  expect(isOwnStop('TaskStop', input, 'cm', 'cm')).toBe(true);
  expect(isOwnStop('TaskStop', input, 'engine', 'cm')).toBe(false);
  expect(isOwnStop('TaskStop', { task_id: 'bash_8' }, 'cm', 'cm')).toBe(false);
  expect(isOwnStop('Bash', input, 'cm', 'cm')).toBe(false);
  answer({ result: STOPPED, text: STOPPED.message });
  await stopping;
  expect(isOwnStop('TaskStop', input, 'cm', 'cm')).toBe(false);
});

test('a stop without its request or its task is not acted on', async ($, on) => {
  const view = bridge(on);
  const tool = taskStop(on, view);

  await view.open($);
  await view.command({ type: 'stop_task', task: 'bash_7' });
  await view.command({ type: 'stop_task', requestId: 's-2', task: 7 });

  expect(tool.calls).toEqual([]);
  expect(await view.sent('task_stop')).toEqual([]);
  await view.close();
});
