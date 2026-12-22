import { useState } from 'react';
import { ProxyEditorSheet } from '@/features/proxies/ProxyEditorSheet';
import type { ProxyId } from '@/ipc/types';

/**
 * 「新增代理伺服器…」 from inside a sheet: the proxy editor opens on top of it instead of
 * replacing it, so what the person entered stays put, and the proxy saved there is handed
 * back to be selected, whatever others were added on the way.
 */
export function useAddProxy(onCreated: (proxyId: ProxyId) => void) {
  const [isOpen, setOpen] = useState(false);
  return {
    open: () => setOpen(true),
    editor: isOpen ? (
      <ProxyEditorSheet isOpen onOpenChange={setOpen} onSaved={(proxy) => onCreated(proxy.id)} />
    ) : null,
  };
}
