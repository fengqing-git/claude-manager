import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { HardwareEdit, HardwareProfile, InstanceView } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { TextField } from '@/ui/TextField';
import fields from '../fields.module.css';
import {
  armCpus,
  deviceLabel,
  diskDevices,
  graphicsDevices,
  isNvme,
  networkDevices,
  usbDevices,
} from './hardwarePresentation';
import styles from './sections.module.css';
import { useInstanceUpdate } from './useInstanceUpdate';

export function HardwareSection({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  const update = useInstanceUpdate(view);
  const hardware = view.instance.hardware;
  // Resolves to whether the edit was saved; the failure itself is shown by `update.error`.
  const commit = (edit: HardwareEdit) =>
    update.applyAsync({ hardware: edit }).then(
      () => true,
      () => false,
    );

  return (
    <div className={styles.section}>
      <SettingsGroup
        title={t('accountSettings.hardware.title')}
        footer={t('accountSettings.hardware.applies')}
      >
        <SettingsRow
          label={t('accountSettings.hardware.preset')}
          description={t('accountSettings.hardware.identityFixed')}
        >
          <span className={styles.state}>{hardware.presetLabel}</span>
        </SettingsRow>
      </SettingsGroup>

      <ProcessorGroup hardware={hardware} commit={commit} />
      <BoardGroup hardware={hardware} commit={commit} />
      <SystemGroup hardware={hardware} commit={commit} />
      <DiskGroup hardware={hardware} commit={commit} />
      <NetworkGroup hardware={hardware} />
      <GraphicsGroup hardware={hardware} />
      <MemoryGroup hardware={hardware} />
      <PeripheralGroup hardware={hardware} />

      {update.error && <ErrorNotice error={update.error} instanceId={view.instance.id} />}
    </div>
  );
}

type Commit = (edit: HardwareEdit) => Promise<boolean>;

function ProcessorGroup({ hardware, commit }: { hardware: HardwareProfile; commit: Commit }) {
  const { t } = useTranslation();
  const { cpu, presentation } = hardware;
  return (
    <SettingsGroup
      title={t('accountSettings.hardware.processor')}
      footer={t('accountSettings.hardware.cpuReference')}
    >
      <SettingsRow label={t('accountSettings.hardware.arch')}>
        <span className={styles.state}>{hardware.arch}</span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.cpuSpec')}>
        <span className={styles.state}>
          {cpu.cores} / {cpu.threads}
        </span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.cpuIds')}>
        <span className={styles.state}>
          0x{cpu.family.toString(16)} / 0x{cpu.model.toString(16)} / 0x
          {cpu.stepping.toString(16)}
        </span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.socket')}>
        <span className={styles.state}>{cpu.socket}</span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.presentedCpu')}>
        <span className={styles.state}>
          {presentation?.armCpu
            ? armCpus[presentation.armCpu]
            : presentation && hardware.arch === 'x86_64'
              ? `${cpu.brand} · QEMU64`
              : t(
                  hardware.arch === 'aarch64'
                    ? 'accountSettings.hardware.hostCpu'
                    : 'accountSettings.hardware.qemuCpu',
                )}
        </span>
      </SettingsRow>
      <EditableRow
        label={t('accountSettings.hardware.cpuBrand')}
        value={cpu.brand}
        onCommit={(cpuBrand) => commit({ cpuBrand })}
      />
    </SettingsGroup>
  );
}

function BoardGroup({ hardware, commit }: { hardware: HardwareProfile; commit: Commit }) {
  const { t } = useTranslation();
  const { board, bios } = hardware;
  return (
    <SettingsGroup title={t('accountSettings.hardware.mainboard')}>
      <SettingsRow label={t('accountSettings.hardware.board')}>
        <span className={styles.state}>
          {board.manufacturer} {board.product}
        </span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.boardVersion')}>
        <span className={styles.state}>{board.version}</span>
      </SettingsRow>
      <FixedRow label={t('accountSettings.hardware.boardSerial')} value={board.serial} />
      <EditableRow
        label={t('accountSettings.hardware.boardAsset')}
        value={board.assetTag}
        isMono
        onCommit={(boardAssetTag) => commit({ boardAssetTag })}
      />
      <SettingsRow label={t('accountSettings.hardware.biosVendor')}>
        <span className={styles.state}>{bios.vendor}</span>
      </SettingsRow>
      <EditableRow
        label={t('accountSettings.hardware.biosVersion')}
        value={bios.version}
        onCommit={(biosVersion) => commit({ biosVersion })}
      />
      <EditableRow
        label={t('accountSettings.hardware.biosDate')}
        value={bios.releaseDate}
        isMono
        onCommit={(biosReleaseDate) => commit({ biosReleaseDate })}
      />
      <SettingsRow label={t('accountSettings.hardware.biosMode')}>
        <span className={styles.state}>
          {t('accountSettings.hardware.biosModeValue', { version: bios.smbiosVersion })}
        </span>
      </SettingsRow>
    </SettingsGroup>
  );
}

function SystemGroup({ hardware, commit }: { hardware: HardwareProfile; commit: Commit }) {
  const { t } = useTranslation();
  const { system, chassis } = hardware;
  return (
    <SettingsGroup title={t('accountSettings.hardware.system')}>
      <SettingsRow label={t('accountSettings.hardware.systemModel')}>
        <span className={styles.state}>
          {system.manufacturer} {system.product} · {system.version}
        </span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.systemFamily')}>
        <span className={styles.state}>{system.family}</span>
      </SettingsRow>
      <EditableRow
        label={t('accountSettings.hardware.systemSku')}
        value={system.sku}
        onCommit={(systemSku) => commit({ systemSku })}
      />
      <FixedRow label={t('accountSettings.hardware.systemSerial')} value={system.serial} />
      <FixedRow label={t('accountSettings.hardware.systemUuid')} value={system.uuid} />
      <SettingsRow label={t('accountSettings.hardware.chassis')}>
        <span className={styles.state}>{chassis.manufacturer}</span>
      </SettingsRow>
      <FixedRow label={t('accountSettings.hardware.chassisSerial')} value={chassis.serial} />
    </SettingsGroup>
  );
}

function DiskGroup({ hardware, commit }: { hardware: HardwareProfile; commit: Commit }) {
  const { t } = useTranslation();
  const disk = hardware.disks[0];
  if (!disk) return null;
  return (
    <SettingsGroup
      title={t('accountSettings.hardware.storage')}
      footer={t(
        isNvme(hardware)
          ? 'accountSettings.hardware.nvmeReference'
          : 'accountSettings.hardware.diskReference',
      )}
    >
      <SettingsRow label={t('accountSettings.hardware.diskModel')}>
        <span className={styles.state}>{disk.model}</span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.presentedDisk')}>
        <span className={styles.state}>
          {hardware.presentation
            ? deviceLabel(diskDevices[hardware.presentation.disk])
            : t('accountSettings.hardware.qemuDisk')}
        </span>
      </SettingsRow>
      <FixedRow label={t('accountSettings.hardware.diskSerial')} value={disk.serial} />
      <EditableRow
        label={t('accountSettings.hardware.diskWwn')}
        value={disk.wwn}
        isMono
        onCommit={(diskWwn) => commit({ diskWwn })}
      />
      <SettingsRow label={t('accountSettings.hardware.diskFirmware')}>
        <span className={styles.state}>
          {disk.firmware} · {disk.bus.toUpperCase()}
        </span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.diskSize')}>
        <span className={styles.state}>
          {t('accountSettings.hardware.gigabytes', { size: disk.sizeGib })}
        </span>
      </SettingsRow>
    </SettingsGroup>
  );
}

function NetworkGroup({ hardware }: { hardware: HardwareProfile }) {
  const { t } = useTranslation();
  const { nic } = hardware;
  return (
    <SettingsGroup title={t('accountSettings.hardware.network')}>
      <SettingsRow label={t('accountSettings.hardware.nicModel')}>
        <span className={styles.state}>
          {nic.vendor} {nic.model}
        </span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.presentedAdapter')}>
        <span className={styles.state}>
          {hardware.presentation
            ? deviceLabel(networkDevices[hardware.presentation.nic])
            : t('accountSettings.hardware.qemuNic')}
        </span>
      </SettingsRow>
      <SettingsRow
        label={t('accountSettings.hardware.nicMac')}
        description={t('accountSettings.hardware.nicMacFixed')}
      >
        <span className={styles.state}>{nic.mac}</span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.referencePci')}>
        <span className={styles.state}>
          {hex(nic.pciVendor)}:{hex(nic.pciDevice)}
        </span>
      </SettingsRow>
    </SettingsGroup>
  );
}

function GraphicsGroup({ hardware }: { hardware: HardwareProfile }) {
  const { t } = useTranslation();
  const { gpu } = hardware;
  return (
    <SettingsGroup title={t('accountSettings.hardware.graphics')}>
      <SettingsRow label={t('accountSettings.hardware.gpuModel')}>
        <span className={styles.state}>
          {gpu.vendor} {gpu.model}
        </span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.presentedAdapter')}>
        <span className={styles.state}>
          {hardware.presentation
            ? t('accountSettings.hardware.pciOnly', {
                device: deviceLabel(graphicsDevices[hardware.presentation.gpu]),
              })
            : t('accountSettings.hardware.qemuGpu')}
        </span>
      </SettingsRow>
      <FixedRow label={t('accountSettings.hardware.gpuSerial')} value={gpu.serial} />
      <FixedRow label={t('accountSettings.hardware.gpuUuid')} value={gpu.uuid} />
      <SettingsRow label={t('accountSettings.hardware.gpuVbios')}>
        <span className={styles.state}>{gpu.vbios}</span>
      </SettingsRow>
    </SettingsGroup>
  );
}

function MemoryGroup({ hardware }: { hardware: HardwareProfile }) {
  const { t } = useTranslation();
  return (
    <SettingsGroup title={t('accountSettings.hardware.memory')}>
      <SettingsRow label={t('accountSettings.hardware.memorySummary')}>
        <span className={styles.state}>{hardware.memorySummary}</span>
      </SettingsRow>
      {hardware.memory.map((module) => (
        <SettingsRow key={module.bank} label={module.bank}>
          <span className={styles.state}>
            {module.manufacturer} {module.partNumber} ·{' '}
            {t('accountSettings.hardware.memoryModule', {
              size: Math.round(module.sizeMib / 1024),
              kind: module.kind,
              speed: module.speedMts,
            })}
          </span>
        </SettingsRow>
      ))}
      {hardware.memory.length === 0 && (
        <SettingsRow label={t('accountSettings.hardware.memorySummary')}>
          <span className={styles.state}>{t('accountSettings.hardware.memoryNoModule')}</span>
        </SettingsRow>
      )}
    </SettingsGroup>
  );
}

function PeripheralGroup({ hardware }: { hardware: HardwareProfile }) {
  const { t } = useTranslation();
  const { display, tpm, usb, acpi } = hardware;
  return (
    <SettingsGroup title={t('accountSettings.hardware.peripherals')}>
      <SettingsRow label={t('accountSettings.hardware.display')}>
        <span className={styles.state}>{display.model}</span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.presentedUsb')}>
        <span className={styles.state}>
          {hardware.presentation
            ? t('accountSettings.hardware.pciOnly', {
                device: deviceLabel(usbDevices[hardware.presentation.usb]),
              })
            : t('accountSettings.hardware.qemuUsb')}
        </span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.displayIds')}>
        <span className={styles.state}>
          {display.manufacturer} / {hex(display.productId, 4)} / {display.serial}
        </span>
      </SettingsRow>
      <SettingsRow label={t('accountSettings.hardware.tpm')}>
        <span className={styles.state}>
          {tpm
            ? `${tpm.manufacturer} · ${tpm.firmwareVersion}`
            : t('accountSettings.hardware.tpmNone')}
        </span>
      </SettingsRow>
      {usb.map((device) => (
        <SettingsRow key={`${device.vendorId}-${device.productId}`} label={device.description}>
          <span className={styles.state}>
            {hex(device.vendorId, 4)}:{hex(device.productId, 4)} · {device.serial}
          </span>
        </SettingsRow>
      ))}
      <SettingsRow label={t('accountSettings.hardware.acpi')}>
        <span className={styles.state}>
          {acpi.oemId.trim()} / {acpi.oemTableId} / {acpi.creator}
        </span>
      </SettingsRow>
    </SettingsGroup>
  );
}

/** A serial number or UUID: fixed once the account exists, shown so that it can be copied. */
function FixedRow({ label, value }: { label: string; value: string }) {
  return (
    <SettingsRow label={label}>
      <span className={classNames(styles.state, 'mono', 'selectable')}>{value}</span>
    </SettingsRow>
  );
}

/** A value applied when the field loses focus or Enter is pressed. */
function EditableRow({
  label,
  value,
  isMono,
  onCommit,
}: {
  label: string;
  value: string;
  isMono?: boolean;
  onCommit: (value: string) => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const [text, setText] = useState(value);
  const [refused, setRefused] = useState(false);
  useEffect(() => setText(value), [value]);
  const commit = () => {
    const trimmed = text.trim();
    if (trimmed === value) return;
    void onCommit(trimmed).then((saved) => {
      if (saved) return;
      setText(value);
      setRefused(true);
    });
  };
  return (
    <SettingsRow label={label}>
      <TextField
        aria-label={label}
        value={text}
        isMono={isMono}
        className={fields.control}
        errorMessage={refused ? t('accountSettings.hardware.notSaved') : undefined}
        onChange={(next) => {
          setText(next);
          setRefused(false);
        }}
        onBlur={commit}
        onKeyDown={(event) => {
          if (event.key === 'Enter') commit();
          if (event.key === 'Escape') setText(value);
        }}
      />
    </SettingsRow>
  );
}

function hex(value: number, width = 4): string {
  return `0x${value.toString(16).padStart(width, '0')}`;
}
