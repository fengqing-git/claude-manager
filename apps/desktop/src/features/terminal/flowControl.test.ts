import { describe, expect, it } from 'vitest';
import { FlowControl } from './flowControl';

function setup({ pieceBytes = 4, batchBytes = 10 } = {}) {
  const rendering: { size: number; done: () => void }[] = [];
  const acknowledged: number[] = [];
  const tasks: (() => void)[] = [];
  const flow = new FlowControl(
    (data, done) => rendering.push({ size: data.byteLength, done }),
    (bytes) => acknowledged.push(bytes),
    (task) => tasks.push(task),
    pieceBytes,
    batchBytes,
  );
  const runTasks = () => {
    for (let task = tasks.shift(); task; task = tasks.shift()) task();
  };
  /** The renderer finishes the piece it holds; the next one follows in its own task. */
  const parse = () => {
    rendering.shift()?.done();
    runTasks();
  };
  return { flow, acknowledged, rendering, tasks, runTasks, parse };
}

describe('FlowControl', () => {
  it('hands the renderer one small piece at a time, each from a task of its own', () => {
    const { flow, rendering, tasks, runTasks, parse } = setup();
    flow.push(new Uint8Array(10));
    expect(rendering).toHaveLength(0);
    expect(tasks).toHaveLength(1);
    runTasks();
    expect(rendering.map((piece) => piece.size)).toEqual([4]);
    parse();
    expect(rendering.map((piece) => piece.size)).toEqual([4]);
    parse();
    expect(rendering.map((piece) => piece.size)).toEqual([2]);
    parse();
    expect(rendering).toHaveLength(0);
    expect(tasks).toHaveLength(0);
  });

  it('acknowledges parsed output in batches, and always once it has caught up', () => {
    const { flow, acknowledged, runTasks, parse } = setup();
    flow.push(new Uint8Array(12));
    runTasks();
    parse();
    parse();
    expect(acknowledged).toEqual([]);
    expect(flow.backlog).toBe(4);
    parse();
    expect(acknowledged).toEqual([12]);
    flow.push(new Uint8Array(3));
    runTasks();
    parse();
    expect(acknowledged).toEqual([12, 3]);
    expect(flow.backlog).toBe(0);
  });

  it('drops output that has not reached the renderer once stopped', () => {
    const { flow, rendering, runTasks, parse } = setup();
    flow.push(new Uint8Array(12));
    runTasks();
    flow.stop();
    parse();
    flow.push(new Uint8Array(4));
    runTasks();
    expect(rendering).toHaveLength(0);
  });

  it('runs a task only once the output before it is parsed, and before what follows', () => {
    const { flow, rendering, runTasks, parse } = setup();
    const done: string[] = [];
    flow.runAfter(() => done.push('first size'));
    expect(done).toEqual(['first size']);
    flow.push(new Uint8Array(6));
    flow.runAfter(() => done.push('size change'));
    flow.push(new Uint8Array(2));
    runTasks();
    parse();
    expect(done).toEqual(['first size']);
    parse();
    expect(done).toEqual(['first size', 'size change']);
    expect(rendering.map((piece) => piece.size)).toEqual([2]);
  });

  it('acknowledges what was parsed before a task, as the renderer caught up', () => {
    const { flow, acknowledged, runTasks, parse } = setup();
    flow.push(new Uint8Array(3));
    flow.runAfter(() => {});
    flow.push(new Uint8Array(3));
    runTasks();
    parse();
    expect(acknowledged).toEqual([3]);
    parse();
    expect(acknowledged).toEqual([3, 3]);
  });

  it('drops waiting tasks once stopped', () => {
    const { flow, runTasks, parse } = setup();
    const done: string[] = [];
    flow.push(new Uint8Array(3));
    flow.runAfter(() => done.push('late'));
    runTasks();
    flow.stop();
    parse();
    flow.runAfter(() => done.push('after stop'));
    expect(done).toEqual([]);
  });

  it('ignores empty chunks and never acknowledges twice', () => {
    const { flow, acknowledged, tasks, runTasks, parse } = setup();
    flow.push(new Uint8Array(0));
    expect(tasks).toHaveLength(0);
    flow.push(new Uint8Array(3));
    runTasks();
    parse();
    flow.flush();
    expect(acknowledged).toEqual([3]);
  });
});
