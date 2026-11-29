import type { Methods } from '../methods';
import type { ComponentInfo, ComponentState } from '../types';
import type { MockRuntime } from './runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

/** Sizes and timing of the Linux download. */
const LINUX = { version: '20261001-1', sizeMib: 1049, seconds: 14 };

function isInstalling(state: ComponentState): boolean {
  return state.kind === 'resolving' || state.kind === 'downloading' || state.kind === 'extracting';
}

/** `components.*`: the Linux image. */
export function componentHandlers(runtime: MockRuntime) {
  const { state } = runtime;
  /** The install under way; set `cancelled` to stop it. */
  let installing: { cancelled: boolean } | null = null;

  const find = (): ComponentInfo =>
    state.components.find((component) => component.id === 'linux') ??
    runtime.fail('not_found', 'component linux', { reference: 'linux' });

  const publish = (patch: Partial<ComponentInfo>) => {
    const component = { ...find(), ...patch };
    const index = state.components.findIndex((candidate) => candidate.id === component.id);
    if (index === -1) state.components.push(component);
    else state.components[index] = component;
    runtime.emit({ event: 'component.changed', data: structuredClone(component) });
    return structuredClone(component);
  };

  /** Resolves, downloads, and unpacks with believable timing. */
  const run = async () => {
    const job = { cancelled: false };
    installing = job;
    const step = (next: ComponentState) => {
      if (job.cancelled) return false;
      publish({ state: next });
      return true;
    };
    if (!step({ kind: 'resolving' })) return false;
    await runtime.sleep(600);
    const ticks = LINUX.seconds * 4;
    for (let tick = 0; tick <= ticks; tick += 1) {
      const percent = Math.round((tick / ticks) * 100);
      const receivedMib = Math.round((LINUX.sizeMib * tick) / ticks);
      if (!step({ kind: 'downloading', percent, receivedMib, totalMib: LINUX.sizeMib })) {
        return false;
      }
      await runtime.sleep(250);
    }
    for (const percent of [10, 35, 60, 85, 100]) {
      if (!step({ kind: 'extracting', percent })) return false;
      await runtime.sleep(400);
    }
    installing = null;
    return !job.cancelled;
  };

  const install: Handler<'components.install'> = () => {
    const linux = find();
    if (isInstalling(linux.state) || linux.state.kind === 'installed') {
      return structuredClone(linux);
    }
    void run().then((finished) => {
      if (finished) {
        publish({ state: { kind: 'installed' }, version: LINUX.version, sizeMib: LINUX.sizeMib });
      }
    });
    return publish({ state: { kind: 'resolving' } });
  };

  const cancel: Handler<'components.cancel'> = () => {
    if (!installing) return structuredClone(find());
    installing.cancelled = true;
    installing = null;
    return publish({ state: { kind: 'notInstalled' } });
  };

  const remove: Handler<'components.remove'> = () => {
    if (installing) runtime.fail('busy', 'the component is being installed');
    return publish({ state: { kind: 'notInstalled' }, version: null, sizeMib: null });
  };

  return {
    'components.list': () => structuredClone(state.components),
    'components.install': install,
    'components.cancel': cancel,
    'components.remove': remove,
  } satisfies { [M in keyof Methods]?: Handler<M> };
}
