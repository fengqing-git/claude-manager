// 協作's methods as the daemon answers them (docs/crew.md), on sample data.
import type { MockRuntime } from '../runtime';
import { directoryHandlers } from './directory';
import { crewIds, goalIds } from './samples';
import { CrewState, type Handlers, refused } from './state';
import { workHandlers } from './work';

export class MockCrew extends CrewState {
  handlers(): Handlers {
    const handlers: Handlers = { ...directoryHandlers(this), ...workHandlers(this) };
    const guarded = Object.entries(handlers).map(([method, handler]) => [
      method,
      (params: never) => {
        if (!this.isUnreadable) return (handler as (params: never) => unknown)(params);
        throw refused('internal', '協作 cannot run: its projects and goals could not be read', {
          reason: 'crew_unreadable',
        });
      },
    ]);
    return Object.fromEntries(guarded) as Handlers;
  }
}

const crews = new WeakMap<MockRuntime, MockCrew>();
let latest: MockCrew | null = null;

/** For tests: the crew of the mock made last. */
export function latestMockCrew(): MockCrew | null {
  return latest;
}

export function crewOf(runtime: MockRuntime): MockCrew {
  let crew = crews.get(runtime);
  if (!crew) {
    crew = new MockCrew(runtime);
    crews.set(runtime, crew);
    latest = crew;
  }
  return crew;
}

export { crewIds, goalIds };
