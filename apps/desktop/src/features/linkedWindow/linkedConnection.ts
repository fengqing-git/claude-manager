import type { Connection, LinkedWindowInfo } from '@/ipc/client';
import { desktopAppFor, provideDesktopApp } from '@/ipc/desktopApp';
import { apiError, DaemonError } from '@/ipc/errors';
import type { MethodName, ParamsOf, ResultOf } from '@/ipc/methods';
import type { DaemonEvent, Preferences, UpdateStatus } from '@/ipc/types';

type Answers = { [M in MethodName]?: (result: ResultOf<M>) => ResultOf<M> };

/** The other computer's updates are for its own window to tell of and to require. */
function withoutUpdate({ current }: UpdateStatus): UpdateStatus {
  return { current, required: false, state: { kind: 'idle' } };
}

/**
 * The connection of a linked window. The background service at its other end runs on the computer
 * the window shows and may be anyone's program: what it tells of that computer is shown, but
 * nothing it says changes or reaches this one.
 *
 * The window keeps this computer's look and language. What only concerns the person at the other
 * computer, such as the first-run flow and updates, stays with that computer's own window. Only
 * what the person just did here copies a text or opens an address. The shell makes sure of less:
 * it copies while the window is in front and somebody used this computer in the last ten seconds,
 * and opens an address once they agreed to it in a dialog of its own.
 */
export function linkedConnection(
  { client, host }: Connection,
  { appearance, language }: LinkedWindowInfo,
): Connection {
  const own = (preferences: Preferences): Preferences => ({
    ...preferences,
    appearance,
    language,
    onboardingDone: true,
    conversationSyncIntroduced: true,
    voice: { ...preferences.voice, enabled: false },
  });

  const answers: Answers = {
    'prefs.get': own,
    'prefs.update': own,
    'crossAccount.setConsent': own,
    'system.snapshot': (snapshot) => ({ ...snapshot, preferences: own(snapshot.preferences) }),
    'update.status': withoutUpdate,
    'update.check': withoutUpdate,
    'update.download': withoutUpdate,
  };

  const heard = (event: DaemonEvent): DaemonEvent | null => {
    switch (event.event) {
      case 'snapshot':
        return { ...event, data: { ...event.data, preferences: own(event.data.preferences) } };
      case 'prefs.changed':
        return { ...event, data: own(event.data) };
      case 'update.changed':
        return null;
      default:
        return event;
    }
  };

  /** Does `act` only while the person's press or key that led to it still counts. */
  const byPerson = async (act: () => Promise<void>): Promise<void> => {
    if (navigator.userActivation?.isActive !== true) {
      throw new DaemonError(
        apiError('invalid_request', 'only the person at this computer does this in the window'),
      );
    }
    await act();
  };

  const linkedHost = {
    ...host,
    copyText: (text: string) => byPerson(() => host.copyText(text)),
    openExternal: (url: string) => byPerson(() => host.openExternal(url)),
  };
  provideDesktopApp(linkedHost, desktopAppFor(host));

  return {
    host: linkedHost,
    client: {
      ...client,
      async call<M extends MethodName>(method: M, params: ParamsOf<M>): Promise<ResultOf<M>> {
        const result = await client.call(method, params);
        const answer = answers[method];
        return answer ? answer(result) : result;
      },
      subscribe: (listener) =>
        client.subscribe((event) => {
          const shown = heard(event);
          if (shown) listener(shown);
        }),
    },
  };
}
