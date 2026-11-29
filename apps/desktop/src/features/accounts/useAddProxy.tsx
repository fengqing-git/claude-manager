import { useQueryClient } from '@tanstack/react-query';
import { useRef, useState } from 'react';
import { ProxyEditorSheet } from '@/features/proxies/ProxyEditorSheet';
import { queryKeys } from '@/ipc/queryKeys';
import type { ProxyId, ProxyServer } from '@/ipc/types';

/**
 * 「新增代理伺服器…」 from inside a sheet: the proxy editor opens on top of it instead of
 * replacing it, so what the person entered stays put, and a proxy created there is handed
 * back to be selected.
 */
export function useAddProxy(onCreated: (proxyId: ProxyId) => void) {
  const queries = useQueryClient();
  const [isOpen, setOpen] = useState(false);
  const known = useRef<ReadonlySet<ProxyId>>(new Set());
  // The proxy list in the cache is updated before the editor closes.
  const proxyIds = () =>
    (queries.getQueryData<ProxyServer[]>(queryKeys.proxies) ?? []).map((proxy) => proxy.id);

  const open = () => {
    known.current = new Set(proxyIds());
    setOpen(true);
  };
  const onOpenChange = (next: boolean) => {
    if (next) return;
    setOpen(false);
    const created = proxyIds().find((id) => !known.current.has(id));
    if (created) onCreated(created);
  };

  return {
    open,
    editor: isOpen ? <ProxyEditorSheet isOpen onOpenChange={onOpenChange} /> : null,
  };
}
