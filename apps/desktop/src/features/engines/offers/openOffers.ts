// What the daemon wants asked once somebody signed in to an account's Claude Desktop
// (docs/engines.md 〈登入後的提示〉): at most one question an account, until a person answers it.
import { type QueryClient, useQuery } from '@tanstack/react-query';
import { queryKeys } from '@/ipc/queryKeys';
import type { EngineOffer, InstanceId } from '@/ipc/types';

const NONE: EngineOffer[] = [];

export function useOpenOffers(): readonly EngineOffer[] {
  const { data = NONE } = useQuery({
    queryKey: queryKeys.engineOffers,
    queryFn: () => NONE,
    // Only the snapshot and `engine.offer` say; there is nothing to ask for.
    enabled: false,
  });
  return data;
}

/** What waits for an answer about `instance`. */
export function useOfferOf(instance: InstanceId): EngineOffer | undefined {
  return useOpenOffers().find((offer) => offer.instance === instance);
}

/** It was answered here; the daemon says the same in a moment. */
export function closeOffer(cache: QueryClient, instance: InstanceId): void {
  cache.setQueryData<EngineOffer[]>(queryKeys.engineOffers, (offers) =>
    offers?.filter((offer) => offer.instance !== instance),
  );
}

/** The answer did not get through: it is asked again, unless a newer one took its place. */
export function reopenOffer(cache: QueryClient, offer: EngineOffer): void {
  cache.setQueryData<EngineOffer[]>(queryKeys.engineOffers, (offers = NONE) =>
    offers.some((each) => each.instance === offer.instance) ? offers : [...offers, offer],
  );
}
