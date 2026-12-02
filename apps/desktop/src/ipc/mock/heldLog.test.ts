import { describe, expect, it } from 'vitest';
import { TerminalLog } from './heldLog';

const bytes = (text: string) => new TextEncoder().encode(text);
const text = (data: Uint8Array) => new TextDecoder().decode(data);

/** A replay as words: output as its text, size changes as `cols×rows`. */
function spelled(items: ReturnType<TerminalLog['replay']>['items']) {
  return items.map((item) =>
    'data' in item ? text(item.data) : `${item.size.cols}×${item.size.rows}`,
  );
}

describe('a held terminal’s log', () => {
  it('replays the output with each size change where it happened', () => {
    const log = new TerminalLog({ cols: 120, rows: 40 });
    log.write(bytes('hello '));
    log.resize({ cols: 100, rows: 30 });
    log.write(bytes('world'));
    log.resize({ cols: 100, rows: 30 });
    const replay = log.replay();
    expect(replay).toMatchObject({ from: 0, size: { cols: 120, rows: 40 } });
    expect(replay.snapshot.byteLength).toBe(0);
    expect(spelled(replay.items)).toEqual(['hello ', '100×30', 'world']);
    expect(log.next).toBe(11);
  });

  it('goes on after what a viewer has, at the size it had there', () => {
    const log = new TerminalLog({ cols: 80, rows: 24 });
    log.write(bytes('abc'));
    log.resize({ cols: 90, rows: 24 });
    log.write(bytes('defgh'));
    const replay = log.replay(5);
    expect(replay).toMatchObject({ from: 5, size: { cols: 90, rows: 24 } });
    expect(spelled(replay.items)).toEqual(['fgh']);
  });

  it('cuts the oldest output past its limit, and draws a snapshot for a viewer behind it', () => {
    const log = new TerminalLog({ cols: 80, rows: 24 }, 8);
    log.write(bytes('12345'));
    log.resize({ cols: 70, rows: 20 });
    log.write(bytes('6789'));
    expect(log.first).toBe(5);
    const fresh = log.replay();
    expect(fresh).toMatchObject({ from: 5, size: { cols: 70, rows: 20 } });
    expect(fresh.snapshot.byteLength).toBeGreaterThan(0);
    expect(spelled(fresh.items)).toEqual(['6789']);
    expect(log.replay(2).from).toBe(5);
    expect(log.replay(7).snapshot.byteLength).toBe(0);
  });
});
