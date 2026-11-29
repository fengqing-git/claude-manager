import { act, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { applyEvent } from '@/ipc/events';
import type { InstanceView, SetupProgress, SetupState, TrafficSample } from '@/ipc/types';
import { ids, sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SetupChecklist } from './SetupChecklist';
import { downloadFigures } from './SetupDownload';

const CLAUDE_CODE = '下載並安裝 Claude Code';
const PACKAGES = '安裝必要套件';

function installing(setup: SetupState): InstanceView {
  const view = sampleInstance('work');
  return {
    ...view,
    status: { ...view.status, state: { kind: 'running' }, setup, proxyHealth: 'healthy' },
  };
}

function downloading(step: 'packages' | 'claudeCode', progress: SetupProgress): SetupState {
  return { kind: 'running', step, progress };
}

/** Renders the checklist, then feeds it the account's traffic, a second at a time. */
async function renderSetup(setup: SetupState, traffic: Partial<TrafficSample>[] = []) {
  const view = renderWithProviders(<SetupChecklist view={installing(setup)} />);
  await screen.findByRole('list', { name: '安裝步驟' });
  for (const sample of traffic) {
    await act(async () => {
      applyEvent(view.queryClient, {
        event: 'instance.traffic',
        data: { instance: ids.work, up: 0, down: 0, sent: 0, received: 0, ...sample },
      });
      // The cache tells its observers a moment later, as it does for the daemon's events.
      await new Promise((resolve) => setTimeout(resolve, 0));
    });
  }
  return view;
}

const stepNamed = (label: string) => screen.getByRole('listitem', { name: `${label}，進行中` });

describe('the setup step’s download', () => {
  it('shows how much of a download of known size is in, on a bar with its value', async () => {
    const { unmount } = await renderSetup(
      downloading('claudeCode', {
        attempt: 1,
        bytes: 42_300_000,
        bytesPerSecond: 3_640_000,
        done: 42_100_000,
        total: 102_117_787,
      }),
    );
    const step = stepNamed(CLAUDE_CODE);
    const bar = within(step).getByRole('progressbar', { name: CLAUDE_CODE });
    expect(bar).toHaveAttribute('aria-valuenow', '42100000');
    expect(bar).toHaveAttribute('aria-valuemin', '0');
    expect(bar).toHaveAttribute('aria-valuemax', '102117787');
    expect(bar).toHaveAttribute('aria-valuetext', '41%');
    expect(step).toHaveTextContent('42.1 MB／102 MB');
    expect(step).toHaveTextContent('3.6 MB/秒');
    expect(step).not.toHaveTextContent('嘗試');
    unmount();
  });

  it('keeps the bar indeterminate while the size is unknown, with what came in and how fast', async () => {
    const { unmount } = await renderSetup(
      downloading('claudeCode', { attempt: 1, bytes: 9_000_000, bytesPerSecond: 1_200_000 }),
    );
    const step = stepNamed(CLAUDE_CODE);
    const bar = within(step).getByRole('progressbar', { name: CLAUDE_CODE });
    expect(bar).not.toHaveAttribute('aria-valuenow');
    expect(bar).not.toHaveAttribute('aria-valuetext');
    expect(step).toHaveTextContent('已下載 9 MB');
    expect(step).toHaveTextContent('1.2 MB/秒');
    unmount();
  });

  it('takes the speed from the live traffic over the step’s five-second average', async () => {
    const { unmount } = await renderSetup(
      downloading('claudeCode', {
        attempt: 1,
        bytes: 12_000_000,
        bytesPerSecond: 1_000_000,
        done: 11_800_000,
        total: 102_117_787,
      }),
      [{ up: 40_000, down: 2_500_000 }],
    );
    const step = stepNamed(CLAUDE_CODE);
    expect(step).toHaveTextContent('2.5 MB/秒');
    expect(step).not.toHaveTextContent('1.0 MB/秒');
    unmount();
  });

  it('leaves the bundled packages a quiet spinner when nothing downloads', async () => {
    const { unmount } = await renderSetup({ kind: 'running', step: 'packages' }, [
      { up: 120, down: 480 },
    ]);
    const step = stepNamed(PACKAGES);
    expect(within(step).queryByRole('progressbar')).toBeNull();
    expect(step).not.toHaveTextContent('/秒');
    unmount();
  });

  it('shows the speed once the network is busy, before the step reports any progress', async () => {
    const { unmount } = await renderSetup({ kind: 'running', step: 'claudeCode' }, [
      { up: 2_000, down: 30_000 },
    ]);
    const step = stepNamed(CLAUDE_CODE);
    expect(within(step).getByRole('progressbar', { name: CLAUDE_CODE })).not.toHaveAttribute(
      'aria-valuenow',
    );
    expect(step).toHaveTextContent('30.0 kB/秒');
    unmount();
  });

  it('turns a stall into a countdown, keeping what came in', async () => {
    const { unmount } = await renderSetup(
      downloading('claudeCode', {
        attempt: 1,
        bytes: 9_100_000,
        bytesPerSecond: 0,
        retryInSeconds: 3,
        done: 8_900_000,
        total: 102_117_787,
      }),
    );
    const step = stepNamed(CLAUDE_CODE);
    expect(within(step).getByText('下載停滯，3 秒後重試')).toBeInTheDocument();
    expect(step).toHaveTextContent('8.9 MB／102 MB');
    expect(step).not.toHaveTextContent('/秒');
    unmount();
  });

  it('shows apt’s download under the packages step when the bundled packages can’t be used', async () => {
    const { unmount } = await renderSetup(
      downloading('packages', {
        attempt: 1,
        bytes: 5_300_000,
        bytesPerSecond: 320_000,
        done: 5_000_000,
        total: 19_412_336,
      }),
    );
    const step = stepNamed(PACKAGES);
    const bar = within(step).getByRole('progressbar', { name: PACKAGES });
    expect(bar).toHaveAttribute('aria-valuemax', '19412336');
    expect(step).toHaveTextContent('5 MB／19.4 MB');
    expect(step).toHaveTextContent('320 kB/秒');
    const claudeCode = screen.getByRole('listitem', { name: `${CLAUDE_CODE}，尚未開始` });
    expect(within(claudeCode).queryByRole('progressbar')).toBeNull();
    unmount();
  });

  it('counts the tries after the first next to the step’s name', async () => {
    const { unmount } = await renderSetup(
      downloading('claudeCode', { attempt: 2, bytes: 4_000_000, bytesPerSecond: 2_000_000 }),
    );
    expect(stepNamed(CLAUDE_CODE)).toHaveTextContent('第 2 次嘗試');
    unmount();
  });
});

describe('the download’s figures', () => {
  const zh = i18n.getFixedT('zh-TW');
  const format = {
    bytes: (bytes: number) => `${(bytes / 1e6).toFixed(1)} MB`,
    rate: (rate: number) => `${(rate / 1e6).toFixed(1)} MB/秒`,
  };
  const progress = { attempt: 1, bytes: 0, bytesPerSecond: 0 };

  it('clamp the bar and drop the speed once the file is complete', () => {
    expect(
      downloadFigures(
        {
          step: 'claudeCode',
          progress: { ...progress, done: 103_000_000, total: 102_000_000 },
          speed: 400_000,
          isActive: true,
        },
        format,
        zh,
      ),
    ).toEqual({ fraction: 1, amount: '102.0 MB／102.0 MB', status: null, isStalled: false });
  });

  it('say nothing about bytes before any came in, and no speed once the network rests', () => {
    expect(
      downloadFigures(
        { step: 'packages', progress, speed: 2_000_000, isActive: false },
        format,
        zh,
      ),
    ).toEqual({ fraction: null, amount: null, status: null, isStalled: false });
  });

  it('count down a stall in place of the speed', () => {
    expect(
      downloadFigures(
        {
          step: 'claudeCode',
          progress: { ...progress, bytes: 9_000_000, retryInSeconds: 3 },
          speed: 120_000,
          isActive: true,
        },
        format,
        zh,
      ),
    ).toEqual({
      fraction: null,
      amount: '已下載 9.0 MB',
      status: '下載停滯，3 秒後重試',
      isStalled: true,
    });
  });
});
