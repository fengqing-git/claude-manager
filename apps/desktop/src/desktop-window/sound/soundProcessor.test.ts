import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { encodeSound } from '../harness/soundEncoder';
import { FIRST_LEAD, SOUND_PROCESSOR, type ToProcessor } from './soundMessages';

interface Processor {
  port: { postMessage: ReturnType<typeof vi.fn>; onmessage: ((event: object) => void) | null };
  process(inputs: Float32Array[][], outputs: Float32Array[][]): boolean;
}

/** Loads the script as an audio thread does, and starts what it registers. */
async function start(): Promise<Processor> {
  const registered = new Map<string, new () => Processor>();
  vi.stubGlobal(
    'AudioWorkletProcessor',
    class {
      readonly port = { postMessage: vi.fn(), onmessage: null };
    },
  );
  vi.stubGlobal('registerProcessor', (name: string, processor: new () => Processor) =>
    registered.set(name, processor),
  );
  await import('./soundProcessor');
  const Registered = registered.get(SOUND_PROCESSOR);
  if (!Registered) throw new Error('nothing was registered');
  return new Registered();
}

const say = (processor: Processor, data: ToProcessor) => processor.port.onmessage?.({ data });

/** The loudest sample of the next `quanta` quanta. */
function listen(processor: Processor, quanta: number): number {
  let loudest = 0;
  for (let quantum = 0; quantum < quanta; quantum++) {
    const output = [new Float32Array(128), new Float32Array(128)];
    expect(processor.process([], [output])).toBe(true);
    for (const sample of output[0] ?? []) loudest = Math.max(loudest, Math.abs(sample));
  }
  return loudest;
}

const chunk = (number: number) => encodeSound(number * 960, new Int16Array(1_920).fill(16_384));

describe('the audio thread’s script', () => {
  beforeEach(() => void vi.resetModules());
  afterEach(() => void vi.unstubAllGlobals());

  it('plays what the page hands on, and falls silent when it is told to', async () => {
    const processor = await start();
    expect(listen(processor, 10)).toBe(0);
    for (let number = 0; number < 20; number++) {
      say(processor, chunk(number));
      listen(processor, 7);
    }
    expect(listen(processor, 1)).toBe(0.5);
    say(processor, 'hush');
    listen(processor, 2);
    expect(listen(processor, 5)).toBe(0);
  });

  it('says how long sound waits, five times a second while some comes', async () => {
    const processor = await start();
    const { postMessage } = processor.port;
    listen(processor, 400);
    expect(postMessage).not.toHaveBeenCalled();
    say(processor, chunk(0));
    listen(processor, 1);
    expect(postMessage.mock.calls).toEqual([[FIRST_LEAD]]);
    say(processor, chunk(1));
    listen(processor, 70);
    expect(postMessage).toHaveBeenCalledTimes(1);
    listen(processor, 10);
    expect(postMessage).toHaveBeenCalledTimes(2);
    listen(processor, 400);
    expect(postMessage).toHaveBeenCalledTimes(2);
  });

  it('is not troubled by a message it cannot read', async () => {
    const processor = await start();
    say(processor, new ArrayBuffer(3));
    expect(listen(processor, 50)).toBe(0);
  });
});
