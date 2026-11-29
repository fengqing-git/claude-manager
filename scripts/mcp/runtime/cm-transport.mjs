import { TextDecoder } from 'node:util';
import { LocalServiceRequests } from './cm-local-services.mjs';

const LINE_LIMIT = 32 * 1024 * 1024;
const CDP_LIMIT = 16 * 1024 * 1024;
const QUEUE_LIMIT = 64 * 1024 * 1024;
const ROOTS_LIMIT = 8;
const ROOTS_TIMEOUT = 180_000;
const object = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);

export class Multiplexer {
  #input;
  #output;
  #pending = [];
  #pendingSize = 0;
  #queue = [];
  #queued = 0;
  #writing = false;
  #stopped = false;
  #cdp;
  #handling = 0;
  #rootId = 1;
  #rootPending = new Map();
  localServices;
  mcp;
  onend;
  prepareMessage = async (message) => message;

  constructor(input, output) {
    this.#input = input;
    this.#output = output;
    this.localServices = new LocalServiceRequests((message) => this.#send('local_services', message));
    this.mcp = {
      start: async () => {
        input.on('data', (chunk) => this.#receive(chunk));
        input.once('end', () => {
          if (this.#stopped) return;
          if (this.#pendingSize) this.#fail();
          else { this.stop(); this.onend?.(0); }
        });
        input.once('error', () => this.#fail());
        input.once('close', () => this.#fail());
        output.once('error', () => this.#fail());
        output.once('close', () => this.#fail());
      },
      send: (message) => this.#send('mcp', message),
      close: async () => this.stop(),
    };
  }

  #fail() {
    if (this.#stopped) return;
    this.stop();
    this.onend?.(1);
  }

  #receive(chunk) {
    if (this.#stopped) return;
    try {
      if (!Buffer.isBuffer(chunk)) chunk = Buffer.from(chunk);
      let from = 0;
      for (;;) {
        const end = chunk.indexOf(10, from);
        const part = chunk.subarray(from, end === -1 ? chunk.length : end);
        if (this.#pendingSize + part.length > LINE_LIMIT || this.#pending.length >= 4096) {
          throw new Error('Frame too large');
        }
        if (part.length) this.#pending.push(part);
        this.#pendingSize += part.length;
        if (end === -1) break;
        const raw = Buffer.concat(this.#pending, this.#pendingSize);
        this.#pending = [];
        this.#pendingSize = 0;
        this.#frame(raw);
        if (this.#stopped) return;
        from = end + 1;
        if (from === chunk.length) break;
      }
    } catch {
      this.#fail();
    }
  }

  #frame(raw) {
    const frame = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(raw));
    if (!object(frame) || Object.keys(frame).length !== 3 || frame.v !== 1
        || !['mcp', 'cdp', 'closed', 'roots', 'local_services'].includes(frame.channel) || !object(frame.message)) {
      throw new Error('Invalid envelope');
    }
    if (frame.channel === 'local_services') {
      if (raw.length > 32 * 1024) throw new Error('Local website frame too large');
      this.localServices.receive(frame.message);
    } else if (frame.channel === 'roots') {
      const { id, valid } = frame.message;
      if (Object.keys(frame.message).length !== 2 || !Object.hasOwn(frame.message, 'id')
          || !Object.hasOwn(frame.message, 'valid') || !Number.isSafeInteger(id) || id <= 0
          || typeof valid !== 'boolean' || !this.#rootPending.has(id)) {
        throw new Error('Invalid root verification response');
      }
      const pending = this.#rootPending.get(id);
      this.#rootPending.delete(id);
      clearTimeout(pending.timer);
      if (valid) pending.resolve(true);
      else { pending.reject(new Error('Filesystem roots changed')); this.#fail(); }
    } else if (frame.channel === 'closed') {
      // The daemon lost the browser connection. Confirming after the close tells it that
      // everything sent from here on belongs to the next connection.
      this.closeCdp();
      void this.#send('closed', {}).catch(() => this.#fail());
    } else if (frame.channel === 'cdp') {
      if (raw.length > CDP_LIMIT || !this.#cdp?.onmessage) throw new Error('Unexpected CDP');
      this.#cdp.onmessage(JSON.stringify(frame.message));
    } else {
      if (++this.#handling > 8) throw new Error('Too many pending MCP inputs');
      void this.prepareMessage(frame.message).then(
        (message) => {
          if (!this.#stopped && message) this.mcp.onmessage?.(message);
        },
        (error) => {
          if (Object.hasOwn(frame.message, 'id')) {
            void this.#send('mcp', { jsonrpc: '2.0', id: frame.message.id,
              error: { code: -32602, message: error?.code === 'CM_UPLOAD_UNAVAILABLE'
                ? 'File uploads are unavailable for managed browsers.'
                : error?.code === 'CM_CONTEXT_UNAVAILABLE'
                  ? 'Managed DevTools uses the current account browser profile; omit isolatedContext.'
                  : 'The requested file is outside managed DevTools access.' } })
              .catch(() => this.#fail());
          } else this.#fail();
        },
      ).finally(() => { this.#handling -= 1; });
    }
  }

  verifyRoots() {
    if (this.#stopped) return Promise.reject(new Error('Transport closed'));
    if (this.#rootPending.size >= ROOTS_LIMIT || !Number.isSafeInteger(this.#rootId)) {
      this.#fail();
      return Promise.reject(new Error('Root verification capacity exceeded'));
    }
    const id = this.#rootId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => this.#fail(), ROOTS_TIMEOUT);
      this.#rootPending.set(id, { resolve, reject, timer });
      void this.#send('roots', { id }).catch(() => this.#fail());
    });
  }

  #send(channel, message) {
    if (this.#stopped || !object(message)) return Promise.reject(new Error('Transport closed'));
    const raw = Buffer.from(`${JSON.stringify({ v: 1, channel, message })}\n`);
    if (raw.length > (channel === 'cdp' ? CDP_LIMIT : LINE_LIMIT)
        || this.#queued + raw.length > QUEUE_LIMIT) {
      this.#fail();
      return Promise.reject(new Error('Transport capacity exceeded'));
    }
    return new Promise((resolve, reject) => {
      this.#queued += raw.length;
      this.#queue.push({ raw, resolve, reject });
      this.#drain();
    });
  }

  #drain() {
    if (this.#writing || this.#stopped) return;
    const next = this.#queue[0];
    if (!next) return;
    this.#writing = true;
    this.#output.write(next.raw, (error) => {
      this.#writing = false;
      if (this.#stopped) return;
      this.#queue.shift();
      this.#queued -= next.raw.length;
      if (error) { next.reject(error); this.#fail(); }
      else { next.resolve(); this.#drain(); }
    });
  }

  createCdp() {
    this.closeCdp();
    const transport = {
      send: (raw) => {
        const message = JSON.parse(raw);
        void this.#send('cdp', message).catch(() => this.#fail());
      },
      close: () => {
        if (this.#cdp === transport) this.closeCdp();
      },
    };
    this.#cdp = transport;
    return transport;
  }

  closeCdp() {
    const current = this.#cdp;
    this.#cdp = undefined;
    current?.onclose?.();
  }

  stop() {
    if (this.#stopped) return;
    this.#stopped = true;
    this.localServices.stop();
    this.closeCdp();
    this.#input.pause();
    this.#pending = [];
    this.#pendingSize = 0;
    for (const pending of this.#rootPending.values()) {
      clearTimeout(pending.timer);
      pending.reject(new Error('Transport closed'));
    }
    this.#rootPending.clear();
    for (const item of this.#queue.splice(0)) item.reject(new Error('Transport closed'));
    this.#queued = 0;
    this.mcp.onclose?.();
  }
}
