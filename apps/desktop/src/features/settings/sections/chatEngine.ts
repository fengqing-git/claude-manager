import type { EngineSwitch } from '@/features/claudeChat/viewer/engineSwitch';
import type { ChatEnginePreference } from '@/ipc/types';

/** What `chat.hello` says of the engine switch: asked when a page shows it, and after a change. */
export const ENGINE_KEY = ['chat', 'engineSwitch'] as const;

/** The preference that turns the new engine on or off: the build's own default when it agrees. */
export function preferenceFor(isOn: boolean, seen: boolean | null): ChatEnginePreference {
  if (seen === isOn) return 'auto';
  return isOn ? 'daemon' : 'app';
}

/** Whether the switch shows on: what the person chose, else what the daemon decided. */
export function isEngineOn(preference: ChatEnginePreference, engine: EngineSwitch | undefined) {
  if (isEnginePaused(engine)) return false;
  if (preference === 'daemon') return true;
  if (preference === 'app') return false;
  return engine?.isOn === true;
}

/** The server turned the new engine off for everyone: nothing here turns it on. */
export function isEnginePaused(engine: EngineSwitch | undefined): boolean {
  return engine?.reason === 'server' && !engine.isOn;
}
