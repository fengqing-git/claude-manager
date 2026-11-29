import json
import os
from pathlib import Path
import shutil
import struct
import subprocess


def read(path):
    try:
        return Path(path).read_text().strip()
    except OSError:
        return None


def run(args):
    result = subprocess.run(args, capture_output=True, text=True, timeout=10)
    return result.stdout.strip() if result.returncode == 0 else None


def embedded_boot_identity():
    identity = run(['findmnt', '-n', '-o', 'UUID', '/'])
    if not identity:
        return []
    found = []
    for folder in ('/boot/grub', '/boot/efi/EFI'):
        for path in sorted(Path(folder).rglob('*')):
            if not path.is_file() or path.is_symlink() or path.stat().st_size > 16 * 1024 * 1024:
                continue
            if path.suffix.lower() != '.efi' and path.name != 'grubenv':
                continue
            raw = path.read_bytes()
            if identity.encode('ascii') not in raw.lower() and identity.encode('utf-16le') not in raw.lower():
                continue
            security_bytes = None
            if raw[:2] == b'MZ' and len(raw) >= 64:
                pe = struct.unpack_from('<I', raw, 60)[0]
                if pe + 26 <= len(raw) and raw[pe:pe + 4] == b'PE\0\0':
                    magic = struct.unpack_from('<H', raw, pe + 24)[0]
                    directories = pe + 24 + (112 if magic == 0x20b else 96)
                    if directories + 40 <= len(raw):
                        security_bytes = struct.unpack_from('<I', raw, directories + 36)[0]
            found.append({'path': str(path), 'size': len(raw), 'mz': raw[:2] == b'MZ',
                          'security_directory_bytes': security_bytes})
    return found


cpu = {}
for line in Path('/proc/cpuinfo').read_text().splitlines():
    if ':' in line:
        key, value = line.split(':', 1)
        cpu.setdefault(key.strip(), value.strip())

dmi = {
    name: read('/sys/class/dmi/id/' + name)
    for name in ('product_uuid', 'product_name', 'product_serial', 'board_name',
                 'board_serial', 'chassis_serial', 'chassis_type', 'bios_vendor', 'bios_version')
}
pci = []
for device in sorted(Path('/sys/bus/pci/devices').glob('*')):
    pci.append({
        'id': read(device / 'vendor') + ':' + read(device / 'device'),
        'class': read(device / 'class'),
        'driver': (device / 'driver').resolve().name if (device / 'driver').exists() else None,
    })
disks = {}
for device in sorted(Path('/sys/block').glob('*')):
    if device.name.startswith(('vd', 'nvme')):
        disks[device.name] = {
            name: read(device / 'device' / name) or read(device / name)
            for name in ('model', 'serial', 'firmware_rev', 'wwid', 'eui', 'nguid', 'uuid')
        }
modules = {}
for module in ('e1000', 'vmxnet3', 'nvme', 'bochs', 'virtio_gpu', 'xhci_pci'):
    result = subprocess.run(['modprobe', '-n', module], capture_output=True, text=True, timeout=5)
    modules[module] = result.returncode == 0

lscpu = json.loads(run(['lscpu', '-J']))
print(json.dumps({
    'kernel': os.uname().release,
    'cpu_part': cpu.get('CPU part'),
    'cpu_implementer': cpu.get('CPU implementer'),
    'cpu_features': cpu.get('Features'),
    'cpu_names': {item['field']: item['data'] for item in lscpu['lscpu']},
    'machine_id': read('/etc/machine-id'),
    'root_filesystem_bytes': os.statvfs('/').f_blocks * os.statvfs('/').f_frsize,
    'dmi': dmi,
    'pci': pci,
    'disks': disks,
    'modules': modules,
    'network': json.loads(run(['ip', '-j', 'addr', 'show'])),
    'blocks': json.loads(run(['lsblk', '-J', '-o', 'NAME,TYPE,UUID,PARTUUID,SERIAL,MODEL,REV'])),
    'boot_config': {
        'embedded_root_identity': embedded_boot_identity(),
        'fstab': read('/etc/fstab'),
        'grub': read('/boot/grub/grub.cfg'),
        'efi_grub': {
            str(path): read(path)
            for path in Path('/boot/efi/EFI').glob('*/grub.cfg')
        },
        'tools': {
            name: shutil.which(name)
            for name in ('fatlabel', 'tune2fs', 'sfdisk', 'grub-install', 'grub-mkimage',
                         'grub-editenv', 'update-grub')
        },
    },
}, sort_keys=True))
