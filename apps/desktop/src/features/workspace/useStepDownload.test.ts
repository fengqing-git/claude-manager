import { renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { readTraffic, type TrafficReading } from '@/ipc/traffic';
import type { SetupState } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { useStepDownload } from './useStepDownload';

const sample = (down: number) => ({ instance: ids.work, up: 0, down, sent: 0, received: 0 });
const busy = readTraffic(null, sample(48_000));
const idle = readTraffic(null, sample(300));

function render(setup: SetupState, traffic: TrafficReading | null) {
  return renderHook(
    (props: { setup: SetupState; traffic: TrafficReading | null }) =>
      useStepDownload(props.setup, props.traffic),
    { initialProps: { setup, traffic } },
  );
}

describe('the running step’s download', () => {
  it('appears with the network, and holds still while it pauses until the step ends', () => {
    const claudeCode: SetupState = { kind: 'running', step: 'claudeCode' };
    const { result, rerender } = render(claudeCode, idle);
    expect(result.current).toBeNull();

    rerender({ setup: claudeCode, traffic: busy });
    expect(result.current).toEqual({ step: 'claudeCode', speed: 48_000, isActive: true });

    rerender({ setup: claudeCode, traffic: idle });
    expect(result.current).toEqual({ step: 'claudeCode', speed: null, isActive: false });

    rerender({ setup: { kind: 'done' }, traffic: idle });
    expect(result.current).toBeNull();
  });

  it('falls back to the progress’s speed before any traffic, and forgets a step that ended', () => {
    const progress = { attempt: 1, bytes: 4_000, bytesPerSecond: 2_000 };
    const packages: SetupState = { kind: 'running', step: 'packages', progress };
    const { result, rerender } = render(packages, null);
    expect(result.current).toEqual({
      step: 'packages',
      progress,
      speed: 2_000,
      isActive: true,
    });

    const failed: SetupState = { kind: 'failed', error: { code: 'internal', message: 'x' } };
    rerender({ setup: failed, traffic: null });
    expect(result.current).toBeNull();
    // The retry's bundled packages download nothing: no reading left over from before.
    rerender({ setup: { kind: 'running', step: 'packages' }, traffic: idle });
    expect(result.current).toBeNull();
  });

  it('never shows for the system step', () => {
    const { result } = render({ kind: 'running', step: 'system' }, busy);
    expect(result.current).toBeNull();
  });
});
