import { useState } from 'react';
import { useGrants } from '@/features/grants/useGrants';

/** An update waiting for the person to agree that it ends the session its plugin hosts. */
export interface AskedUpdate {
  name: string;
  update: () => void;
}

/**
 * Updating restarts a plugin, which ends the session it hosts: such an update waits for the
 * person to agree to it (`EndsSessionDialog`), any other goes at once.
 */
export function useUpdateGate() {
  const grants = useGrants();
  const [asked, setAsked] = useState<AskedUpdate | null>(null);
  const [isOpen, setIsOpen] = useState(false);
  return {
    update: (plugin: { id: string; name: string }, update: () => void) => {
      if (grants.some((grant) => grant.plugin === plugin.id)) {
        setAsked({ name: plugin.name, update });
        setIsOpen(true);
      } else {
        update();
      }
    },
    dialog: { asked, isOpen, onOpenChange: setIsOpen },
  };
}
