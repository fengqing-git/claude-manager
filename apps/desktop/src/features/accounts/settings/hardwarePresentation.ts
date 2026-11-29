import type { HardwareProfile } from '@/ipc/types';

type Presentation = NonNullable<HardwareProfile['presentation']>;
type Device = { name: string; pci: string };

export const armCpus: Record<NonNullable<Presentation['armCpu']>, string> = {
  icestormM1Max: 'Icestorm-M1-Max · MIDR 0x610f0280',
  firestormM1Max: 'Firestorm-M1-Max · MIDR 0x610f0290',
  blizzardM2: 'Blizzard-M2 · MIDR 0x610f0320',
  avalancheM2: 'Avalanche-M2 · MIDR 0x610f0330',
  blizzardM2Max: 'Blizzard-M2-Max · MIDR 0x610f0380',
  avalancheM2Max: 'Avalanche-M2-Max · MIDR 0x610f0390',
};

export const networkDevices: Record<Presentation['nic'], Device> = {
  virtioTransitional: { name: 'VirtIO Ethernet (transitional)', pci: '1af4:1000' },
  virtioModern: { name: 'VirtIO Ethernet (modern)', pci: '1af4:1041' },
  vmxnet3: { name: 'VMware VMXNET3', pci: '15ad:07b0' },
};

export const diskDevices: Record<Presentation['disk'], Device> = {
  virtioTransitional: { name: 'VirtIO block (transitional)', pci: '1af4:1001' },
  virtioModern: { name: 'VirtIO block (modern)', pci: '1af4:1042' },
  nvmeIntel: { name: 'NVMe · Intel', pci: '8086:5845' },
  nvmeRedHat: { name: 'NVMe · Red Hat', pci: '1b36:0010' },
};

export const graphicsDevices: Record<Presentation['gpu'], Device> = {
  virtio: { name: 'VirtIO GPU', pci: '1af4:1050' },
  bochs: { name: 'Bochs display', pci: '1234:1111' },
};

export const usbDevices: Record<Presentation['usb'], Device> = {
  qemuXhci: { name: 'QEMU xHCI', pci: '1b36:000d' },
  necXhci: { name: 'NEC uPD720200 xHCI', pci: '1033:0194' },
};

export function deviceLabel(device: Device): string {
  return `${device.name} · ${device.pci}`;
}

export function isNvme(hardware: HardwareProfile): boolean {
  const disk = hardware.presentation?.disk;
  return disk === 'nvmeIntel' || disk === 'nvmeRedHat';
}
