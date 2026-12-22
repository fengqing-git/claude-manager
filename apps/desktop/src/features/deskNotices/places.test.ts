import { describe, expect, it } from 'vitest';
import { previewPlugins } from '@/ipc/mock/pluginFrames';
import type {
  ClaudeEngineSetting,
  ClaudeEngineState,
  ClaudeEngines,
  InstalledPlugin,
  PluginPlacement,
} from '@/ipc/types';
import { sampleInstance } from '@/test/fixtures';
import { signInWaiting } from './AccountPlace';
import { pageToShow } from './PluginPlace';

describe('the page of a plugin that a card leads to', () => {
  const weather = previewPlugins()[0] as InstalledPlugin;
  const storm: PluginPlacement = {
    id: 'storm',
    place: 'window',
    entry: 'ui/storm.html',
    title: 'Storm',
    floating: true,
  };

  it('is the one 「開啟」 shows, whichever the card names', () => {
    expect(pageToShow(weather)?.id).toBe('forecast');
    expect(pageToShow(weather, 'board')?.id).toBe('forecast');
    expect(pageToShow(weather, 'gone')?.id).toBe('forecast');
  });

  it('is never one that floats, which only the plugin opens', () => {
    const { placements } = weather;
    expect(pageToShow({ ...weather, placements: [storm, ...placements] }, 'storm')?.id).toBe(
      'forecast',
    );
    expect(pageToShow({ ...weather, placements: [storm] }, 'storm')).toBeNull();
  });

  it('is none of a plugin that is off, or that Claude Manager stopped', () => {
    expect(pageToShow({ ...weather, enabled: false }, 'board')).toBeNull();
    const stopped = previewPlugins().find((plugin) => plugin.blocked !== null);
    expect(stopped && pageToShow(stopped)).toBeNull();
  });
});

describe('the sign-in an account waits for', () => {
  const READY: ClaudeEngineState = { state: 'ready', email: 'a@example.com' };
  const ENDED: ClaudeEngineState = { state: 'ended', email: 'a@example.com' };
  const OUT: ClaudeEngineState = { state: 'signed_out' };
  const waiting = (engines: ClaudeEngines, engine: ClaudeEngineSetting = 'auto') => {
    const view = sampleInstance('work');
    return signInWaiting({
      ...view,
      instance: { ...view.instance, engine },
      status: { ...view.status, engines },
    });
  };

  it('is the one it works with, once that cannot go on', () => {
    expect(waiting({ cli: ENDED, desktop: OUT, auto: 'cli' })).toBe('cli');
    expect(waiting({ cli: READY, desktop: ENDED, auto: 'cli' }, 'desktop')).toBe('desktop');
    expect(waiting({ cli: OUT, desktop: OUT })).toBe('cli');
  });

  it('is the other one when only that ended, and none while both go on', () => {
    expect(waiting({ cli: READY, desktop: ENDED, auto: 'cli' })).toBe('desktop');
    expect(waiting({ cli: READY, desktop: OUT, auto: 'cli' })).toBeNull();
    const asked: ClaudeEngineState = { state: 'needs_authorization', email: 'b@example.com' };
    expect(waiting({ cli: READY, desktop: asked, auto: 'cli' })).toBeNull();
  });
});
