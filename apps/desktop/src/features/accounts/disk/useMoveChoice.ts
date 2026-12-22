import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDiskLocations } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { shareMacDisk } from '@/lib/diskPlaces';
import { type Destination, destinations, PICKED } from './destinations';
import { accountIn, placeOf } from './places';
import { useFolderCheck } from './useFolderCheck';

/** Where an account's sandbox could go, which place is chosen, and whether it fits there. */
export function useMoveChoice({ instance }: InstanceView) {
  const { t } = useTranslation();
  const { data: places } = useDiskLocations({ fresh: true });
  const { choice, isBusy, choose } = useFolderCheck();
  const [wanted, setWanted] = useState<string | null>(null);
  const current = instance.diskLocation ?? null;
  const place = placeOf(places, instance.id);
  const check = choice?.check ?? null;
  const isAlreadyThere = check?.existing !== undefined && check.existing === current;
  const picked = choice && check && !isAlreadyThere ? { folder: choice.folder, check } : null;
  const list = places ? destinations(places, current, picked, t) : [];
  const usable = list.filter((each) => each.missing === undefined);
  // What the person picked, while it is still there; else the first that works.
  const chosen: Destination | undefined = usable.find((each) => each.key === wanted) ?? usable[0];
  // Without a copy the sandbox's size says nothing about the room it takes.
  const isCopied = !place || !chosen || !shareMacDisk(place.path, chosen.path);
  const need = isCopied ? accountIn(place, instance.id)?.neededBytes : undefined;
  const free = chosen?.availableBytes;
  return {
    places,
    /** The place it is in now. */
    place,
    list,
    chosen,
    select: setWanted,
    choose: async () => {
      const answer = await choose();
      if (answer?.check) setWanted(answer.check.existing ?? PICKED);
    },
    isChoosing: isBusy,
    refusal: choice?.error ?? null,
    isAlreadyThere,
    /** What the folder just picked is like, while it is the one chosen. */
    check: chosen?.key === PICKED ? check : null,
    space: need !== undefined && free !== undefined ? { need, free, isShort: need > free } : null,
  };
}

export type MoveChoice = ReturnType<typeof useMoveChoice>;
