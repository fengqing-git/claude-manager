({
  async basic(c) {
    if (document.body?.dataset.fixture !== c.nonce) throw Error('page nonce');
    if (await fetch(c.base + 'asset', {cache: 'no-store'}).then(r => r.text()) !== c.nonce) throw Error('guest nonce');
    if (await fetch(c.host, {cache: 'no-store'}).then(r => r.text()) !== c.hostNonce) throw Error('host nonce');
    return true;
  },
  async hostDenied(c) {
    if (document.body?.dataset.fixture !== c.nonce) throw Error('page nonce');
    try { await fetch(c.host, {cache: 'no-store'}); }
    catch (error) { if (error.name === 'TypeError') return true; throw error; }
    throw Error('ungranted host reached');
  },
  async socket(c) {
    const socket = new WebSocket(c.base.replace('http:', 'ws:') + 'socket');
    await new Promise((ok, bad) => {
      socket.onopen = ok; socket.onerror = bad;
      setTimeout(() => bad(Error('socket open timeout')), 5000);
    });
    window.cmLocalSocket = socket;
    return this.socketAlive(c);
  },
  async socketAlive(c) {
    if (!window.cmLocalSocket || cmLocalSocket.readyState !== 1) throw Error('socket not open');
    await new Promise((ok, bad) => {
      cmLocalSocket.onmessage = e => e.data === c.nonce ? ok() : bad(Error('foreign socket nonce'));
      cmLocalSocket.onerror = bad; cmLocalSocket.send(c.nonce);
      setTimeout(() => bad(Error('socket echo timeout')), 5000);
    });
    return true;
  },
  async warm(c) {
    const data = await fetch(c.base + 'body-large', {cache: 'reload'}).then(r => r.arrayBuffer());
    if (data.byteLength !== 8 * 1024 * 1024 || new TextDecoder().decode(data.slice(0, c.nonce.length)) !== c.nonce || new TextDecoder().decode(data.slice(-c.nonce.length)) !== c.nonce) throw Error('warm body nonce');
    window.cmLocalCache = await caches.open('cm-private-' + c.nonce);
    await cmLocalCache.put(c.base + 'cached-body', new Response('cache:' + c.nonce + 'x'.repeat(8 * 1024 * 1024)));
    return true;
  },
  async holdBodies(c) {
    window.cmLocalReaders = [];
    const keep = async (response, prefix) => {
      const clone = response.clone(), parts = clone.body.tee();
      for (const stream of [response.body, ...parts]) {
        const reader = stream.getReader(), first = await reader.read();
        if (first.done || first.value.byteLength >= 8 * 1024 * 1024 || !new TextDecoder().decode(first.value).startsWith(prefix)) throw Error('no unread body remained');
        cmLocalReaders.push(reader);
      }
    };
    const cached = await fetch(c.base + 'body-large', {cache: 'only-if-cached', mode: 'same-origin'});
    if (cached.status !== 200) throw Error('no HTTP cache hit');
    await keep(cached, c.nonce);
    await keep(await cmLocalCache.match(c.base + 'cached-body'), 'cache:' + c.nonce);
    if (cmLocalReaders.length !== 6) throw Error('body reader count');
    return true;
  },
  async register(c) {
    const registration = await navigator.serviceWorker.register(c.base + 'sw.js', {scope: c.base});
    await navigator.serviceWorker.ready;
    const end = Date.now() + 10000;
    while (!navigator.serviceWorker.controller && Date.now() < end) await new Promise(ok => setTimeout(ok, 20));
    if (!navigator.serviceWorker.controller || registration.scope !== c.base) throw Error('SW not controlling own scope');
    return await fetch(c.base + 'worker-boot', {cache: 'no-store'}).then(r => r.text());
  },
  async holdEvents(c) {
    window.cmLocalHeld = new Set();
    navigator.serviceWorker.addEventListener('message', e => {
      if (e.data === 'held:synthetic:' + c.nonce || e.data === 'held:stream:' + c.nonce) cmLocalHeld.add(e.data);
    });
    window.cmLocalOldFetches = ['synthetic', 'stream'].map(kind => fetch(c.base + 'held-' + kind, {cache: 'no-store'}).then(r => r.text()).then(() => 'exposed', e => e.name === 'TypeError' ? 'denied' : 'wrong-error'));
    const end = Date.now() + 10000;
    while (cmLocalHeld.size !== 2 && Date.now() < end) await new Promise(ok => setTimeout(ok, 20));
    if (cmLocalHeld.size !== 2) throw Error('SW events were not both dispatched before revoke');
    return true;
  },
  async afterReenable(c) {
    navigator.serviceWorker.controller.postMessage('release:' + c.nonce);
    const old = await Promise.all(cmLocalOldFetches);
    if (old.length !== 2 || old.some(result => result !== 'denied')) throw Error('old SW event revived');
    for (const reader of cmLocalReaders) {
      let denied = false;
      try { await reader.read(); } catch (error) { if (error.name !== 'AbortError' && error.name !== 'TypeError') throw error; denied = true; }
      if (!denied) throw Error('old unread clone/tee body revived');
    }
    if (cmLocalSocket.readyState !== 3) throw Error('old socket revived');
    if (await fetch(c.base + 'fresh', {cache: 'no-store'}).then(r => r.text()) !== 'fresh:' + c.nonce) throw Error('new SW request failed');
    const fresh = await cmLocalCache.match(c.base + 'cached-body').then(r => r.text());
    if (!fresh.startsWith('cache:' + c.nonce)) throw Error('new cache reader failed');
    return true;
  },
  async revoked(c) {
    for (const route of ['asset', 'fresh', 'offline']) {
      let denied = false;
      try { await fetch(c.base + route, {cache: 'no-store'}); } catch (error) { if (error.name !== 'TypeError') throw error; denied = true; }
      if (!denied) throw Error('revoked new HTTP/SW request succeeded');
    }
    let denied = false;
    try { await cmLocalCache.match(c.base + 'cached-body'); } catch (error) { if (error.name !== 'SecurityError') throw error; denied = true; }
    if (!denied) throw Error('held cache bypassed revoke');
    return true;
  },
  async cold(c) {
    if (document.body?.dataset.fixture !== c.nonce || !navigator.serviceWorker.controller) throw Error('cold SW did not control offline navigation');
    const boot = await fetch(c.base + 'worker-boot', {cache: 'no-store'}).then(r => r.text());
    if (typeof boot !== 'string' || boot.length !== 36 || boot === c.oldWorkerBoot) throw Error('SW did not start a new global');
    const cache = await caches.open('cm-private-' + c.nonce);
    if (!(await cache.match(c.base + 'cached-body').then(r => r.text())).startsWith('cache:' + c.nonce)) throw Error('cold cache miss');
    return boot;
  },
  async unregister(c) {
    const registration = await navigator.serviceWorker.getRegistration(c.base);
    if (!registration || registration.scope !== c.base || !await registration.unregister()) throw Error('own SW unregister failed');
    return true;
  },
  async uncontrolled(c) {
    if (document.body?.dataset.fixture !== c.nonce || navigator.serviceWorker.controller !== null) throw Error('page remained SW controlled');
    if (await fetch(c.base + 'asset', {cache: 'no-store'}).then(r => r.text()) !== c.nonce) throw Error('uncontrolled request failed');
    return true;
  },
  async cleanup(c) {
    if (window.cmLocalSocket) cmLocalSocket.close();
    const registration = await navigator.serviceWorker.getRegistration(c.base);
    if (registration && registration.scope === c.base) await registration.unregister();
    await caches.delete('cm-private-' + c.nonce);
    return true;
  }
})
