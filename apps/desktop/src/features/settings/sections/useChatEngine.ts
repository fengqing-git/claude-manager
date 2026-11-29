import { type QueryClient, useQuery, useQueryClient } from '@tanstack/react-query';
import { readEngineSwitch } from '@/features/claudeChat/viewer/engineSwitch';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { chatCalls } from '@/ipc/chat';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useUpdatePreferences } from '@/ipc/mutations';
import { usePreferences } from '@/ipc/queries';
import { ENGINE_KEY, isEngineOn, isEnginePaused, preferenceFor } from './chatEngine';

/** Where the build's own default was last seen: `auto` follows it, so a choice equal to it is `auto`. */
const buildDefaults = new WeakMap<QueryClient, boolean>();

/**
 * The new conversation engine's switch, as 「設定 › 進階」 and 「設定 › 手機」 both show it (`stage2.md`,
 * 遷移與回退): what the person chose, else what the daemon decided, and the change that writes the
 * choice. Both pages read and refresh the same answer, so they always agree.
 */
export function useChatEngine() {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const { data: preferences } = usePreferences();
  const { data: engine } = useQuery({
    queryKey: ENGINE_KEY,
    queryFn: () => readEngineSwitch(chatCalls(client)),
    // Nothing tells the app when the server pauses it: asked again whenever a page shows it.
    refetchOnMount: 'always',
  });
  const update = useUpdatePreferences({
    onError: (error) => showError(error),
    // Awaited, so a choice shows until the engine is read again: `auto` follows what it says.
    onSettled: () => queryClient.invalidateQueries({ queryKey: ENGINE_KEY }),
  });
  const preference = preferences?.chatEngine ?? 'auto';
  if (preferences && preference === 'auto' && engine?.reason === 'build') {
    buildDefaults.set(queryClient, engine.isOn);
  }
  return {
    hasPreferences: preferences !== undefined,
    /** The daemon answered `chat.hello`, or could not. */
    isKnown: engine !== undefined,
    isOn: isEngineOn(preference, engine),
    isPaused: isEnginePaused(engine),
    isPending: update.isPending,
    /** Writes the choice; `onDone` once the daemon kept it. Settles either way. */
    turn(isOn: boolean, onDone?: () => void): Promise<void> {
      const seen = buildDefaults.get(queryClient) ?? null;
      return update.mutateAsync({ chatEngine: preferenceFor(isOn, seen) }).then(
        () => onDone?.(),
        () => undefined,
      );
    },
  };
}
