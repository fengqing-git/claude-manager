"""Run with python3 -B crates/cm-instance/tests/disk_identity_test.py."""

import copy
import importlib.util
import os
from pathlib import Path
import tempfile
import sys
import struct
import unittest
from unittest import mock
import uuid


SCRIPT = Path(__file__).resolve().parents[1] / "assets/cm-disk-identity.py"
SPEC = importlib.util.spec_from_file_location("disk_identity", SCRIPT)
MODULE = importlib.util.module_from_spec(SPEC)
sys.path.insert(0, str(SCRIPT.parent))
SPEC.loader.exec_module(MODULE)
sys.path.pop(0)
BOOT = sys.modules["cm_disk_boot"]

ROOT = "3d11ed6b-47d9-409e-9c12-61037f4c4430"
ROOT_PART = "d578426d-3a55-45ea-9d4c-1440f71724d1"
EFI_PART = "0464167b-39b3-4131-a627-53dcd812cd3c"
DISK = "b9b207da-55ed-4d18-93fb-e2cf83a98c79"
NEXT_ROOT = "11111111-1111-4111-8111-111111111111"
NEXT_PART = "22222222-2222-4222-8222-222222222222"
NEXT_EFI_PART = "33333333-3333-4333-8333-333333333333"
REPLACEMENTS = {ROOT: NEXT_ROOT, ROOT_PART: NEXT_PART, EFI_PART: NEXT_EFI_PART,
                "8244-ac0b": "19AB-28CD"}


def table():
    return {"partitiontable": {
        "label": "gpt", "device": "/dev/loop7", "unit": "sectors", "sectorsize": 512,
        "id": DISK, "firstlba": 34, "lastlba": 131038, "partitions": [
            {"node": "/dev/loop7p1", "start": 32768, "size": 65536,
             "type": sorted(MODULE.ROOT_TYPES)[0], "uuid": ROOT_PART, "name": "root"},
            {"node": "/dev/loop7p15", "start": 2048, "size": 16384,
             "type": MODULE.EFI, "uuid": EFI_PART, "name": "EFI"},
        ]}}


def efi_image(identity=ROOT, *, signed=False, machine=0xaa64):
    data = bytearray(512)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 60, 64)
    data[64:68] = b"PE\0\0"
    struct.pack_into("<H", data, 68, machine)
    struct.pack_into("<H", data, 84, 240)
    struct.pack_into("<H", data, 88, 0x20b)
    struct.pack_into("<II", data, 232, 400 if signed else 0, 100 if signed else 0)
    return bytes(data) + identity.encode("ascii")


@unittest.skipUnless(os.name == "posix", "uses sparse truncate on a POSIX filesystem")
class DiskFileTests(unittest.TestCase):
    def test_accepts_sparse_1tib_and_8192gib_without_allocating_them(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "disk.img"
            with path.open("w+b") as disk:
                for size in [1024 << 30, 8192 << 30]:
                    with self.subTest(size=size):
                        disk.truncate(size)
                        info = MODULE.new_disk_info(disk.fileno())
                        self.assertEqual(size, info.st_size)
                        self.assertLessEqual(info.st_blocks * 512, 1 << 20)

    def test_refuses_zero_unaligned_and_larger_than_8192gib(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "disk.img"
            with path.open("w+b") as disk:
                for size in [0, (4 << 20) - 512, (1024 << 30) + 1, (8192 << 30) + 512]:
                    with self.subTest(size=size):
                        disk.truncate(size)
                        with self.assertRaisesRegex(MODULE.Refused, "invalid_new_disk"):
                            MODULE.new_disk_info(disk.fileno())
                        self.assertLessEqual(os.fstat(disk.fileno()).st_blocks * 512, 1 << 20)


class PartitionTests(unittest.TestCase):
    def test_accepts_current_arm_and_x64_efi_layouts(self):
        for kind in MODULE.ROOT_TYPES:
            raw = table()
            raw["partitiontable"]["partitions"][0]["type"] = kind
            parsed = MODULE.partition_table(raw, "/dev/loop7", 64 << 20)
            self.assertEqual([1, 15], [part["number"] for part in parsed["parts"]])
            raw["partitiontable"]["partitions"].append({
                "node": "/dev/loop7p14", "start": 18432, "size": 1024,
                "type": MODULE.BIOS, "uuid": NEXT_PART,
            })
            self.assertEqual(3, len(MODULE.partition_table(raw, "/dev/loop7", 64 << 20)["parts"]))

    def test_refuses_a_bios_boot_partition_larger_than_grub_needs(self):
        for sectors, refused in [((16 << 20) // 512, False), ((16 << 20) // 512 + 1, True)]:
            with self.subTest(sectors=sectors):
                raw = table()
                raw["partitiontable"]["lastlba"] = 262100
                raw["partitiontable"]["partitions"].append({
                    "node": "/dev/loop7p14", "start": 98304, "size": sectors,
                    "type": MODULE.BIOS, "uuid": NEXT_PART,
                })
                if refused:
                    with self.assertRaisesRegex(MODULE.Refused, "unsupported_bios_boot_partition"):
                        MODULE.partition_table(raw, "/dev/loop7", 128 << 20)
                else:
                    self.assertEqual(3, len(MODULE.partition_table(raw, "/dev/loop7", 128 << 20)["parts"]))

    def test_refuses_unknown_tables_and_sector_sizes(self):
        for key, value in [("label", "dos"), ("device", "/dev/sda"), ("unit", "bytes"),
                           ("sectorsize", 4096), ("firstlba", -1), ("lastlba", 131072)]:
            with self.subTest(key=key):
                raw = table()
                raw["partitiontable"][key] = value
                with self.assertRaises(MODULE.Refused):
                    MODULE.partition_table(raw, "/dev/loop7", 64 << 20)

    def test_refuses_overlaps_out_of_bounds_and_non_integer_extents(self):
        for changes in [{"start": 4096}, {"size": 200000}, {"start": True},
                        {"size": 0}, {"start": -1}, {"start": "32768"}]:
            with self.subTest(changes=changes):
                raw = table()
                raw["partitiontable"]["partitions"][0].update(changes)
                with self.assertRaises(MODULE.Refused):
                    MODULE.partition_table(raw, "/dev/loop7", 64 << 20)

    def test_refuses_duplicate_invalid_and_unexpected_partitions(self):
        for changes in [{"node": "/dev/sda1"}, {"node": "/dev/loop7p129"},
                        {"node": "/dev/loop7p15"}, {"uuid": EFI_PART},
                        {"uuid": "not-a-guid"}, {"type": str(uuid.uuid4())},
                        {"name": "newline\n"}, {"attrs": "0;false"}, {"unknown": 1}]:
            with self.subTest(changes=changes):
                raw = table()
                raw["partitiontable"]["partitions"][0].update(changes)
                with self.assertRaises(MODULE.Refused):
                    MODULE.partition_table(raw, "/dev/loop7", 64 << 20)
        raw = table()
        raw["partitiontable"]["id"] = ROOT_PART
        with self.assertRaisesRegex(MODULE.Refused, "duplicate_disk_identifier"):
            MODULE.partition_table(raw, "/dev/loop7", 64 << 20)

    def test_rewrites_only_identifiers_and_relocates_backup_gpt_for_grown_disks(self):
        parsed = MODULE.partition_table(table(), "/dev/loop7", 64 << 20)
        changed = copy.deepcopy(parsed)
        changed["id"] = NEXT_ROOT
        changed["parts"][0]["uuid"] = NEXT_PART
        data = MODULE.table_input(changed, "/dev/loop7", 128 << 20).decode("ascii")
        self.assertIn("last-lba: 262110\n", data)
        self.assertIn("label-id: " + NEXT_ROOT, data)
        self.assertIn("start=32768, size=65536", data)
        self.assertIn("uuid=" + NEXT_PART, data)
        self.assertIn("uuid=" + EFI_PART, data)
        self.assertEqual(ROOT_PART, parsed["parts"][0]["uuid"])

    def test_new_guids_skip_all_previous_and_newly_assigned_values(self):
        used = {ROOT}
        with mock.patch.object(MODULE.uuid, "uuid4", side_effect=[uuid.UUID(ROOT), uuid.UUID(NEXT_ROOT)]):
            self.assertEqual(NEXT_ROOT, MODULE.fresh_uuid(used))
        self.assertEqual({ROOT, NEXT_ROOT}, used)

    def test_fat_identifier_is_validated_without_accepting_labels(self):
        self.assertEqual("8244-AC0B", MODULE.fat_identifier("8244-ac0b"))
        for value in [None, "CIDATA", "12345678", "1234-567G"]:
            with self.assertRaises(MODULE.Refused):
                MODULE.fat_identifier(value)


class BootReferenceTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        for name in ["etc", "boot/grub", "boot/efi/EFI/debian", "boot/efi/EFI/BOOT"]:
            (self.root / name).mkdir(parents=True, exist_ok=True)
        (self.root / "etc/fstab").write_text(
            "PARTUUID=" + ROOT_PART.upper() + " / ext4 defaults 0 1\n"
            "PARTUUID=" + EFI_PART + " /boot/efi vfat defaults 0 2\n")
        (self.root / "boot/grub/grub.cfg").write_text(
            "search --fs-uuid " + ROOT.upper() + "\nlinux /boot/vmlinuz root=PARTUUID=" + ROOT_PART)
        (self.root / "boot/efi/EFI/debian/grub.cfg").write_text("search.fs_uuid " + ROOT + " root\n")
        self.bootloader = self.root / "boot/efi/EFI/BOOT/BOOTAA64.EFI"
        self.bootloader.write_bytes(b"MZ-unaltered-bootloader\x00\xff")

    def test_updates_fstab_grub_and_efi_text_case_insensitively(self):
        before = self.bootloader.read_bytes()
        changes, count = MODULE.replacement_plan(self.root, REPLACEMENTS)
        self.assertEqual(5, count)
        MODULE.apply_references(self.root, changes)
        self.assertEqual([], MODULE.replacement_plan(self.root, REPLACEMENTS)[0])
        self.assertIn("PARTUUID=" + NEXT_PART, (self.root / "etc/fstab").read_text())
        self.assertIn("PARTUUID=" + NEXT_EFI_PART, (self.root / "etc/fstab").read_text())
        self.assertIn(NEXT_ROOT, (self.root / "boot/grub/grub.cfg").read_text())
        self.assertIn(NEXT_ROOT, (self.root / "boot/efi/EFI/debian/grub.cfg").read_text())
        self.assertEqual(before, self.bootloader.read_bytes())

    def test_refuses_efi_binaries_with_embedded_identifiers(self):
        for encoded in [ROOT.encode("ascii"), ROOT.upper().encode("ascii"), ROOT.encode("utf-16le")]:
            with self.subTest(encoded=encoded):
                self.bootloader.write_bytes(b"MZ" + encoded)
                with self.assertRaisesRegex(MODULE.Refused, "embedded_boot_identifier"):
                    MODULE.replacement_plan(self.root, REPLACEMENTS)

    def test_rebuilds_only_unsigned_generated_grub_and_preserves_signed_vendor_efi(self):
        core = self.root / "boot/grub/arm64-efi/core.efi"
        core.parent.mkdir()
        core.write_bytes(efi_image())
        signed = efi_image("vendor-code-without-instance-identity", signed=True)
        self.bootloader.write_bytes(signed)
        changes, count = MODULE.replacement_plan(self.root, REPLACEMENTS, allow_rebuild=True)
        self.assertEqual(6, count)
        with mock.patch.object(BOOT, "generated_bootloader", return_value=efi_image(NEXT_ROOT)) as generator:
            MODULE.apply_references(self.root, changes, REPLACEMENTS, NEXT_ROOT, command=mock.Mock())
        generator.assert_called_once()
        self.assertEqual(NEXT_ROOT, generator.call_args.args[1])
        self.assertIn(NEXT_ROOT.encode(), core.read_bytes())
        self.assertNotIn(ROOT.encode(), core.read_bytes())
        self.assertEqual(signed, self.bootloader.read_bytes())
        self.assertEqual([], MODULE.replacement_plan(self.root, REPLACEMENTS)[0])

    def test_rebuilds_both_unsigned_grub_images_of_the_x64_layout(self):
        folder = self.root / "boot/grub/x86_64-efi"
        folder.mkdir()
        images = [folder / "core.efi", folder / "grub.efi"]
        for image in images:
            image.write_bytes(efi_image(machine=0x8664))
        self.bootloader.write_bytes(efi_image("vendor-code-without-instance-identity", signed=True))
        changes, _ = MODULE.replacement_plan(self.root, REPLACEMENTS, allow_rebuild=True)
        with mock.patch.object(BOOT, "generated_bootloader",
                               return_value=efi_image(NEXT_ROOT, machine=0x8664)) as generator:
            MODULE.apply_references(self.root, changes, REPLACEMENTS, NEXT_ROOT, command=mock.Mock())
        self.assertEqual(2, generator.call_count)
        for image in images:
            self.assertNotIn(ROOT.encode(), image.read_bytes())
        self.assertEqual([], MODULE.replacement_plan(self.root, REPLACEMENTS)[0])

    def test_removes_the_bios_core_image_on_the_x64_layout_only(self):
        self.assertIsNone(BOOT.bios_core(self.root, False))
        BOOT.remove_bios_core(self.root, False)
        core = self.root / BOOT.BIOS_CORE
        core.parent.mkdir(parents=True)
        core.write_bytes(b"core image search.fs_uuid " + ROOT.encode())
        (core.parent / "boot.img").write_bytes(b"boot sector")
        self.assertEqual(core, BOOT.bios_core(self.root, True))
        BOOT.remove_bios_core(self.root, True)
        self.assertFalse(core.exists())
        self.assertTrue((core.parent / "boot.img").exists())
        BOOT.remove_bios_core(self.root, True)

    def test_refuses_a_bios_core_image_it_cannot_place(self):
        core = self.root / BOOT.BIOS_CORE
        core.parent.mkdir(parents=True)
        core.write_bytes(b"core image")
        with self.assertRaisesRegex(MODULE.Refused, "unsupported_bios_boot_layout"):
            BOOT.remove_bios_core(self.root, False)
        self.assertTrue(core.exists())
        os.link(core, core.parent / "copy.img")
        with self.assertRaisesRegex(MODULE.Refused, "invalid_boot_configuration"):
            BOOT.bios_core(self.root, True)
        (core.parent / "copy.img").unlink()
        core.unlink()
        core.symlink_to(self.root / "etc/fstab")
        with self.assertRaisesRegex(MODULE.Refused, "linked_boot_configuration"):
            BOOT.remove_bios_core(self.root, True)
        self.assertTrue(os.path.lexists(core))

    def test_refuses_rewriting_signed_or_unknown_embedded_bootloaders(self):
        self.bootloader.write_bytes(efi_image(signed=True))
        with self.assertRaisesRegex(MODULE.Refused, "signed_boot_identifier"):
            MODULE.replacement_plan(self.root, REPLACEMENTS, allow_rebuild=True)
        self.bootloader.write_bytes(b"MZ-unchanged")
        (self.root / "boot/efi/EFI/debian/unknown.efi").write_bytes(efi_image())
        with self.assertRaisesRegex(MODULE.Refused, "unknown_embedded_bootloader"):
            MODULE.replacement_plan(self.root, REPLACEMENTS, allow_rebuild=True)

    def test_generated_grub_requires_valid_arm64_or_x64_unsigned_pe(self):
        self.assertEqual("arm64-efi", BOOT.unsigned_efi(efi_image()))
        self.assertEqual("x86_64-efi", BOOT.unsigned_efi(efi_image(machine=0x8664)))
        for data in [b"MZ", efi_image(machine=0x14c), b"not PE"]:
            with self.assertRaises(MODULE.Refused):
                BOOT.unsigned_efi(data)

    def test_environment_is_updated_with_grub_editenv_arguments(self):
        path = self.root / "boot/grub/grubenv"
        path.write_bytes(b"# GRUB Environment Block\nsaved_entry=gnulinux-" + ROOT.encode())
        runner = mock.Mock(return_value=("saved_entry=gnulinux-" + ROOT.upper() + "\n").encode())
        BOOT.update_environment(path, REPLACEMENTS, runner)
        self.assertEqual(
            ["/usr/bin/grub-editenv", str(path), "set", "saved_entry=gnulinux-" + NEXT_ROOT],
            runner.call_args.args[0],
        )

    def test_refuses_linked_boot_configuration_without_touching_the_target(self):
        external = self.root / "external"
        external.write_text("preserve")
        fstab = self.root / "etc/fstab"
        fstab.unlink()
        fstab.symlink_to(external)
        with self.assertRaisesRegex(MODULE.Refused, "linked_boot_configuration"):
            MODULE.replacement_plan(self.root, REPLACEMENTS)
        self.assertEqual("preserve", external.read_text())

    def test_refuses_hardlinked_boot_files(self):
        import os
        original = self.root / "etc/fstab"
        os.link(original, self.root / "linked")
        with self.assertRaisesRegex(MODULE.Refused, "invalid_boot_configuration"):
            MODULE.replacement_plan(self.root, REPLACEMENTS)

    def test_refuses_symlinked_boot_directories(self):
        grub = self.root / "boot/grub"
        grub.rename(self.root / "boot/other")
        grub.symlink_to("other", target_is_directory=True)
        with self.assertRaisesRegex(MODULE.Refused, "linked_boot_configuration"):
            MODULE.replacement_plan(self.root, REPLACEMENTS)

    def test_rejects_symlinked_efi_parents_before_mounting(self):
        boot = self.root / "boot"
        boot.rename(self.root / "original-boot")
        boot.symlink_to("original-boot", target_is_directory=True)
        with self.assertRaisesRegex(MODULE.Refused, "invalid_boot_directory"):
            MODULE.safe_directory(self.root, "boot/efi")

    def test_refuses_a_config_changed_after_preflight(self):
        changes, _ = MODULE.replacement_plan(self.root, REPLACEMENTS)
        fstab = self.root / "etc/fstab"
        fstab.write_text("changed during initialization")
        with self.assertRaisesRegex(MODULE.Refused, "boot_configuration_changed"):
            MODULE.apply_references(self.root, changes)
        self.assertEqual("changed during initialization", fstab.read_text())

    def test_requires_fstab_grub_and_an_efi_bootloader(self):
        self.bootloader.unlink()
        with self.assertRaisesRegex(MODULE.Refused, "missing_efi_bootloader"):
            MODULE.replacement_plan(self.root, REPLACEMENTS)
        self.bootloader.write_bytes(b"MZ")
        (self.root / "etc/fstab").unlink()
        with self.assertRaisesRegex(MODULE.Refused, "missing_boot_configuration"):
            MODULE.replacement_plan(self.root, REPLACEMENTS)


class BiosBootTests(unittest.TestCase):
    def test_zeroes_exactly_the_partition_and_verifies_it(self):
        size = 3 * 1024 * 1024 + 512
        partition = (b"core image search.fs_uuid " + ROOT.encode()).ljust(size, b"\x01")
        with tempfile.TemporaryFile() as handle:
            handle.write(partition + b"next partition")
            handle.flush()
            fd = handle.fileno()
            self.assertFalse(MODULE.cleared(fd, size))
            MODULE.zero(fd, size)
            self.assertTrue(MODULE.cleared(fd, size))
            handle.seek(size)
            self.assertEqual(b"next partition", handle.read())

    def test_refuses_to_clear_anything_but_a_block_device_of_the_expected_size(self):
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "not-a-partition"
            path.write_bytes(b"keep")
            with self.assertRaisesRegex(MODULE.Refused, "invalid_bios_boot_partition"):
                MODULE.clear_bios_boot(str(path), 4)
            self.assertEqual(b"keep", path.read_bytes())


class CommandTests(unittest.TestCase):
    def test_refuses_unknown_filesystem_commands(self):
        for argv in [["/usr/bin/sh"], ["/tmp/tune2fs"], ["sfdisk"]]:
            with self.assertRaisesRegex(MODULE.Refused, "unexpected_filesystem_tool"):
                MODULE.command(argv)

    def test_failing_filesystem_tools_stop_the_operation(self):
        result = subprocess_result = mock.Mock(returncode=4, stdout=b"private filesystem output")
        with mock.patch.object(MODULE.subprocess, "run", return_value=result):
            with self.assertRaisesRegex(MODULE.Refused, "filesystem_tool_failed"):
                MODULE.command(["/usr/sbin/e2fsck", "-f", "-n", "/dev/loop7p1"])
        self.assertEqual(4, subprocess_result.returncode)


if __name__ == "__main__":
    unittest.main()
