import { useNavigate } from '@tanstack/react-router';
import { useInstances } from '@/ipc/queries';
import type { InstanceId, InstanceView } from '@/ipc/types';
import { useOnce } from './useOnce';

/** Goes to an account's page, or to every account's when it is gone; the account once known. */
export function useAccountPage(instance: InstanceId): InstanceView | undefined {
  const navigate = useNavigate();
  const { data: accounts } = useInstances();
  const view = accounts?.find((each) => each.instance.id === instance);
  useOnce(
    accounts
      ? () => {
          if (view) void navigate({ to: '/accounts/$slot', params: { slot: view.instance.slot } });
          else void navigate({ to: '/accounts' });
        }
      : null,
  );
  return view;
}
