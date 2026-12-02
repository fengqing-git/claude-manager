import { describe, expect, it } from 'vitest';
import { FlowControl } from './flowControl';

function setup({ pieceBytes = 4, batchBytes = 10 } = {}) {
  const rendering: { size: number; bytes: Uint8Array; done: () => void }[] = [];
  const acknowledged: number[] = [];
  const tasks: (() => void)[] = [];
  const flow = new FlowControl(
    (data, done) => rendering.push({ size: data.byteLength, bytes: data.slice(), done }),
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
  /** Pushes each chunk and lets the renderer parse everything; returns the pieces it was handed. */
  const renderAll = (chunks: Uint8Array[]) => {
    const pieces: Uint8Array[] = [];
    for (const chunk of chunks) flow.push(chunk);
    runTasks();
    for (let piece = rendering[0]; piece; piece = rendering[0]) {
      pieces.push(piece.bytes);
      parse();
    }
    return pieces;
  };
  return { flow, acknowledged, rendering, tasks, runTasks, parse, renderAll };
}

const encoder = new TextEncoder();
/** Throws on bytes that stop inside a character. */
const strict = new TextDecoder('utf-8', { fatal: true });

function concatenated(pieces: Uint8Array[]): Uint8Array {
  return Uint8Array.from(pieces.flatMap((piece) => [...piece]));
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

  it('never ends a piece inside a character, wherever the output was cut', () => {
    const text = 'a…b。「這」é😀 done';
    const bytes = encoder.encode(text);
    for (let cut = 0; cut <= bytes.byteLength; cut += 1) {
      const { renderAll } = setup({ pieceBytes: 64 });
      const pieces = renderAll([bytes.subarray(0, cut), bytes.subarray(cut)]);
      for (const piece of pieces) expect(() => strict.decode(piece)).not.toThrow();
      expect(strict.decode(concatenated(pieces))).toBe(text);
    }
  });

  it('keeps characters whole when it cuts long output into pieces itself', () => {
    const text = '這是一段很長的輸出…😀'.repeat(6);
    const { renderAll } = setup({ pieceBytes: 4 });
    const pieces = renderAll([encoder.encode(text)]);
    expect(pieces.length).toBeGreaterThan(1);
    for (const piece of pieces) {
      expect(piece.byteLength).toBeLessThanOrEqual(4);
      expect(() => strict.decode(piece)).not.toThrow();
    }
    expect(strict.decode(concatenated(pieces))).toBe(text);
  });

  it('holds the start of a character, then acknowledges it with the rest', () => {
    const { flow, acknowledged, rendering, tasks, runTasks, parse } = setup();
    const ellipsis = encoder.encode('…');
    flow.push(ellipsis.subarray(0, 2));
    expect(tasks).toHaveLength(0);
    expect(flow.backlog).toBe(2);
    flow.push(ellipsis.subarray(2));
    runTasks();
    expect(rendering.map((piece) => piece.size)).toEqual([3]);
    parse();
    expect(acknowledged).toEqual([3]);
    expect(flow.backlog).toBe(0);
  });

  it('runs a task before a character still unfinished, and draws it whole after', () => {
    const { flow, rendering, runTasks, parse } = setup();
    const done: string[] = [];
    const ellipsis = encoder.encode('…');
    flow.push(Uint8Array.from([0x61, ...ellipsis.subarray(0, 1)]));
    flow.runAfter(() => done.push('size change'));
    flow.push(ellipsis.subarray(1));
    runTasks();
    expect(rendering.map((piece) => piece.size)).toEqual([1]);
    expect(done).toEqual([]);
    parse();
    expect(done).toEqual(['size change']);
    expect(rendering.map((piece) => strict.decode(piece.bytes))).toEqual(['…']);
  });

  it('passes bytes that are not UTF-8 through unchanged', () => {
    const bytes = Uint8Array.from([0x41, 0xff, 0x80, 0x80, 0x80, 0x80, 0xc3, 0x28, 0xf8, 0x42]);
    for (let cut = 0; cut <= bytes.byteLength; cut += 1) {
      const { renderAll } = setup();
      const pieces = renderAll([bytes.subarray(0, cut), bytes.subarray(cut)]);
      expect(concatenated(pieces)).toEqual(bytes);
    }
  });

  it('forgets a held start of a character once stopped', () => {
    const { flow, rendering, runTasks } = setup();
    flow.push(encoder.encode('…').subarray(0, 2));
    flow.stop();
    flow.push(encoder.encode('…').subarray(2));
    runTasks();
    expect(rendering).toHaveLength(0);
  });
});
