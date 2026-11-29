(async () => {
  const owner = __CM_STORAGE_OWNER__;
  const expected = __CM_STORAGE_EXPECTED__;
  const cacheName = "cm-browser-gate-storage-v1";
  const cacheKey = new Request(location.origin + "/gate/storage-owner");
  const database = await new Promise((resolve, reject) => {
    const request = indexedDB.open("cm-browser-gate-storage-v1", 1);
    let refused = false;
    const fail = () => {
      refused = true;
      reject(new Error("Dedicated IndexedDB could not open"));
    };
    request.onupgradeneeded = () => request.result.createObjectStore("state");
    request.onerror = fail;
    request.onblocked = fail;
    request.onsuccess = () => {
      if (refused) request.result.close();
      else resolve(request.result);
    };
  });

  const readDatabase = () => new Promise((resolve, reject) => {
    const transaction = database.transaction("state", "readonly");
    const request = transaction.objectStore("state").get("owner");
    transaction.oncomplete = () => resolve(request.result ?? null);
    transaction.onerror = () => reject(new Error("Dedicated IndexedDB read failed"));
    transaction.onabort = () => reject(new Error("Dedicated IndexedDB read aborted"));
  });
  const readCache = async () => {
    const response = await caches.match(cacheKey, {cacheName});
    return response ? await response.text() : null;
  };

  try {
    const before = {indexeddb: await readDatabase(), cache_storage: await readCache()};
    if (before.indexeddb !== expected || before.cache_storage !== expected) {
      return {before, after: null, written: false};
    }
    await new Promise((resolve, reject) => {
      const transaction = database.transaction("state", "readwrite");
      transaction.objectStore("state").put(owner, "owner");
      transaction.oncomplete = resolve;
      transaction.onerror = () => reject(new Error("Dedicated IndexedDB write failed"));
      transaction.onabort = () => reject(new Error("Dedicated IndexedDB write aborted"));
    });
    const cache = await caches.open(cacheName);
    await cache.put(cacheKey, new Response(owner, {headers: {"Content-Type": "text/plain"}}));
    const after = {indexeddb: await readDatabase(), cache_storage: await readCache()};
    return {before, after, written: true};
  } finally {
    database.close();
  }
})()
