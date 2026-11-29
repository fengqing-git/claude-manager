# Only the devices a Linux VM uses. Everything else stays out of the binary.
CONFIG_ARM_VIRT=y
# Upstream only selects it when TCG is built; HVF's in-kernel GICv3 needs it too.
CONFIG_ARM_GICV3=y
CONFIG_VIRTIO_PCI=y
CONFIG_VIRTIO_BLK=y
CONFIG_NVME_PCI=y
# NVMe references the SPDM backend even when no SPDM endpoint is configured.
CONFIG_SPDM_SOCKET=y
CONFIG_VIRTIO_GPU=y
CONFIG_BOCHS_DISPLAY=y
CONFIG_VIRTIO_NET=y
CONFIG_VMXNET3_PCI=y
CONFIG_VIRTIO_RNG=y
# Free page reporting returns memory Linux no longer uses (docs/vm.md).
CONFIG_VIRTIO_BALLOON=y
CONFIG_VIRTIO_SERIAL=y
CONFIG_VHOST_USER_FS=y
CONFIG_USB=y
CONFIG_USB_XHCI=y
CONFIG_USB_XHCI_PCI=y
CONFIG_USB_XHCI_NEC=y
CONFIG_USB_HID=y
