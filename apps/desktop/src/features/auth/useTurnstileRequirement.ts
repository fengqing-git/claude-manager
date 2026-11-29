import { useCallback, useState } from 'react';
import { useSignInOptions } from '@/ipc/queries';

/**
 * Whether sending a code needs the human check, as the server's switch says when signing in
 * starts; undefined until it answers. Once the server refused a code sent without the check
 * (the switch was turned back on), the check stays for as long as the screen is open.
 */
export function useTurnstileRequirement(enabled = true) {
  const { data, refetch } = useSignInOptions(enabled);
  const [isInsisted, setInsisted] = useState(false);
  const insist = useCallback(() => {
    setInsisted(true);
    void refetch();
  }, [refetch]);
  const isRequired: boolean | undefined = isInsisted || data?.turnstile;
  return { isRequired, insist };
}

export type TurnstileRequirement = ReturnType<typeof useTurnstileRequirement>;
