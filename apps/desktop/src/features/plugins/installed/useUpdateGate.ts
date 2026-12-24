import { useRef, useState } from 'react';
import { useSessionCheck } from '@/features/grants/useGrants';
import type { InstalledPlugin } from '@/ipc/types';

/** An update waiting for the person to agree that it ends the session its plugin hosts. */
export interface AskedUpdate {
  name: string;
  /** Whether there is one; false when nobody can say. */
  isCertain: boolean;
  update: () => void;
}

type Updated = Pick<InstalledPlugin, 'id' | 'name' | 'abilities'>;

/** Few plugins can host a session; the others never wait to learn whether one is under way. */
const canHost = ({ abilities }: Updated): boolean =>
  abilities.does.some((ability) => ability.scope === 'sessions.host');

/**
 * Updating restarts a plugin, which ends the session it hosts: such an update waits for the
 * person to agree to it (`EndsSessionDialog`), as does one where nobody can say whether there is
 * a session. Any other goes at once.
 */
export function useUpdateGate() {
  const sessions = useSessionCheck();
  const [asked, setAsked] = useState<AskedUpdate | null>(null);
  const [isOpen, setIsOpen] = useState(false);
  const reading = useRef(new Set<string>());
  return {
    update: (plugin: Updated, update: () => void) => {
      const decide = (endsSession: boolean | null) => {
        if (endsSession === false) return update();
        setAsked({ name: plugin.name, isCertain: endsSession === true, update });
        setIsOpen(true);
      };
      const known = sessions.known(plugin.id);
      if (known !== null || !canHost(plugin)) return decide(known === true);
      // Pressed again meanwhile, it is still the one update.
      if (reading.current.has(plugin.id)) return;
      reading.current.add(plugin.id);
      void sessions.read(plugin.id).then((holds) => {
        reading.current.delete(plugin.id);
        decide(holds);
      });
    },
    dialog: { asked, isOpen, onOpenChange: setIsOpen },
  };
}
