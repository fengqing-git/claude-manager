import type { LogTail } from '../client';
import type { TailLogs } from '../types';
import type { MockRuntime } from './runtime';

const SAMPLE = [
  'INFO cm_daemon::server: listening path=run/cm.sock',
  'INFO cm_daemon::server: client connected client=gui version=0.1.0',
  'INFO cm_daemon::instance: starting account=claude1',
  'INFO cm_netstack::health: proxy healthy proxy=tokyo1.example.net latency_ms=84',
  'INFO cm_vm::helper: virtual machine started account=claude1 cpus=4 memory_mib=8192',
  'INFO cm_guest::ssh: connected over vsock account=claude1 elapsed_ms=3120',
  'INFO cm_daemon::folders: mounted folders account=claude1 count=4',
  'INFO cm_daemon::session: session opened account=claude1 kind=claude client=cli',
  'WARN cm_netstack::health: proxy unreachable proxy=kr-backup.example.com error="connection refused"',
  'INFO cm_daemon::session: session closed account=claude2 exit_code=0',
  'INFO cm_daemon::idle: idle timer started account=claude4 minutes=30',
  'INFO cm_daemon::instance: stopped account=claude4 reason=idle',
];

function line(index: number, at: number): string {
  const text = SAMPLE[index % SAMPLE.length] ?? '';
  return `${new Date(at).toISOString()} ${text}`;
}

export function tailLogs(
  runtime: MockRuntime,
  params: TailLogs,
  onLine: (line: string) => void,
): LogTail {
  let closed = false;
  const count = Math.min(params.lines, 10_000, 80);
  const start = runtime.now() - count * 41_000;
  for (let index = 0; index < count; index += 1) onLine(line(index, start + index * 41_000));
  let next = count;
  const follow = () => {
    if (closed) return;
    onLine(line(next, runtime.now()));
    next += 1;
    runtime.schedule(2500 + Math.random() * 3000, follow);
  };
  if (params.follow) runtime.schedule(2000, follow);
  return {
    close() {
      closed = true;
    },
  };
}
