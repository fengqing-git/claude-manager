export function isManagedTargetUrl(raw) {
  if (typeof raw !== 'string') return false;
  if (raw === '') return true;
  let url;
  try { url = new URL(raw); } catch { return false; }
  if (['http:', 'https:', 'data:'].includes(url.protocol)) return true;
  if (url.protocol === 'blob:') {
    const content = url.href.slice(url.protocol.length).split('#', 1)[0];
    if (content.startsWith('null/') && content.length > 5) return true;
    try { return ['http:', 'https:'].includes(new URL(content).protocol); }
    catch { return false; }
  }
  return url.protocol === 'about:' && !url.hostname && !url.username && !url.password
    && !url.port && (url.pathname === 'blank' || url.pathname === 'blank/');
}

export class ManagedBrowser {
  #mux;
  #puppeteer;
  #browser;
  #pending;
  #generation = 0;
  #closed = false;

  constructor(mux, puppeteer) {
    this.#mux = mux;
    this.#puppeteer = puppeteer;
  }

  async ensureBrowser() {
    if (this.#closed) throw new Error('Managed DevTools is closed');
    if (this.#browser?.connected) return this.#browser;
    if (this.#pending) return this.#pending;
    const generation = ++this.#generation;
    const connect = this.#puppeteer.connect({
      transport: this.#mux.createCdp(),
      defaultViewport: null,
      handleDevToolsAsPage: false,
      protocolTimeout: 30_000,
      targetFilter: (target) => isManagedTargetUrl(target.url()),
    }).then(async (browser) => {
      if (this.#closed || generation !== this.#generation) {
        await browser.disconnect();
        throw new Error('Managed browser connection was abandoned');
      }
      this.#browser = browser;
      browser.once('disconnected', () => {
        if (this.#browser === browser) this.#browser = undefined;
      });
      return browser;
    });
    this.#pending = connect;
    try { return await connect; }
    finally { if (this.#pending === connect) this.#pending = undefined; }
  }

  abandonPendingAttempt() {
    this.#generation += 1;
    this.#pending = undefined;
    const browser = this.#browser;
    this.#browser = undefined;
    this.#mux.closeCdp();
    return Promise.resolve(browser?.disconnect()).catch(() => {});
  }

  async close() {
    this.#closed = true;
    await this.abandonPendingAttempt();
  }
}
