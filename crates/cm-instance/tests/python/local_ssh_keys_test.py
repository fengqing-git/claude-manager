"""Tests the authorized_keys helper against a temporary home folder.

Run: python3 -I local_ssh_keys_test.py <folder holding authorized_keys.py>
"""

import base64
import io
import json
import os
import stat
import sys
import tempfile
import unittest
from unittest import mock

# Nothing is left next to the helper's source.
sys.dont_write_bytecode = True
sys.path.insert(0, sys.argv.pop(1))
import authorized_keys  # noqa: E402



def key(number):
    return base64.b64encode(authorized_keys.BLOB_START + bytes([number]) * 32).decode()


def line(number):
    return b"ssh-ed25519 " + key(number).encode() + b" cm-local-access"


# What cloud-init wrote at the first boot: the key Claude Manager itself signs in with.
MANAGEMENT = b"ssh-ed25519 " + key(255).encode() + b" cm-client"


def request(keys):
    return io.BytesIO(json.dumps({"keys": keys}).encode() + b"\n")


class Home(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.home = self.temporary.name
        self.folder = os.path.join(self.home, ".ssh")
        self.file = os.path.join(self.folder, "authorized_keys")

    def tearDown(self):
        self.temporary.cleanup()

    def put(self, data, mode=0o600):
        os.makedirs(self.folder, mode=0o700, exist_ok=True)
        with open(self.file, "wb") as target:
            target.write(data)
        os.chmod(self.file, mode)

    def content(self):
        with open(self.file, "rb") as source:
            return source.read()

    def update(self, *numbers):
        return self.send(request([key(number) for number in numbers]))

    def send(self, source):
        output = io.BytesIO()
        authorized_keys.update(source, output, self.home)
        answer = output.getvalue()
        self.assertTrue(answer.endswith(b"\n"))
        self.assertEqual(answer.count(b"\n"), 1)
        return json.loads(answer)

    def refusal(self, operation):
        with self.assertRaises(authorized_keys.Refused) as caught:
            operation()
        return caught.exception.reason

    def leftovers(self):
        return [name for name in os.listdir(self.folder) if name != "authorized_keys"]


class UpdateTests(Home):
    def test_creates_a_private_folder_and_file_for_the_user(self):
        self.assertEqual(self.update(1), {"state": "saved"})
        folder = os.stat(self.folder)
        saved = os.stat(self.file)
        self.assertEqual(stat.S_IMODE(folder.st_mode), 0o700 & ~current_umask())
        self.assertEqual(stat.S_IMODE(saved.st_mode), 0o600)
        self.assertEqual((folder.st_uid, saved.st_uid), (os.getuid(), os.getuid()))
        self.assertEqual(self.content(), line(1) + b"\n")
        self.assertEqual(self.leftovers(), [])

    def test_keeps_the_management_key_and_every_other_byte(self):
        others = (
            MANAGEMENT
            + b"\n# a comment that mentions cm-local-access\n\n"
            + b'no-pty,command="echo hi there" ssh-rsa AAAAB3NzaC1yc2E= someone@laptop\r\n'
            + b"\tssh-ed25519 AAAAC3Nza \xff\xfe not text\n"
        )
        self.put(others)
        self.assertEqual(self.update(1, 2)["state"], "saved")
        self.assertEqual(self.content(), others + line(1) + b"\n" + line(2) + b"\n")
        self.assertEqual(self.update()["state"], "saved")
        self.assertEqual(self.content(), others)
        self.assertEqual(self.leftovers(), [])

    def test_a_second_run_changes_nothing(self):
        self.put(MANAGEMENT + b"\n")
        self.update(1, 2)
        before = os.stat(self.file)
        content = self.content()
        self.assertEqual(self.update(1, 2)["state"], "saved")
        self.assertEqual(self.update(2, 1)["state"], "saved")
        after = os.stat(self.file)
        self.assertEqual((after.st_ino, after.st_mtime_ns), (before.st_ino, before.st_mtime_ns))
        self.assertEqual(self.content(), content)

    def test_an_empty_list_removes_all_of_ours_and_creates_nothing(self):
        self.assertEqual(self.update()["state"], "saved")
        self.assertFalse(os.path.exists(self.folder))
        os.mkdir(self.folder)
        self.assertEqual(self.update()["state"], "saved")
        self.assertFalse(os.path.exists(self.file))

        self.put(line(1) + b"\n" + MANAGEMENT + b"\n" + line(2) + b"\n")
        self.assertEqual(self.update()["state"], "saved")
        self.assertEqual(self.content(), MANAGEMENT + b"\n")
        self.put(line(1) + b"\n")
        self.assertEqual(self.update()["state"], "saved")
        self.assertEqual(self.content(), b"")

    def test_sets_exactly_the_given_keys_without_moving_the_others(self):
        self.put(line(1) + b"\n" + MANAGEMENT + b"\n" + line(2) + b"\n# end\n")
        self.update(2, 3)
        self.assertEqual(
            self.content(), MANAGEMENT + b"\n" + line(2) + b"\n# end\n" + line(3) + b"\n"
        )
        self.put(line(1) + b"\n" + line(1) + b"\n" + MANAGEMENT + b"\n")
        self.update(1)
        self.assertEqual(self.content(), line(1) + b"\n" + MANAGEMENT + b"\n")

    def test_only_plain_lines_with_our_comment_are_ours(self):
        retyped = b"  ssh-ed25519\t" + key(1).encode() + b"  cm-local-access \r"
        others = (
            b"# " + line(1) + b"\n"
            + b"no-pty " + line(1) + b"\n"
            + b"ssh-rsa AAAAB3NzaC1yc2E= cm-local-access\n"
            + line(1) + b" too\n"
            + b"ssh-ed25519 " + key(1).encode() + b" cm-local-access-old\n"
        )
        self.put(others + retyped + b"\n")
        self.update(1)
        self.assertEqual(self.content(), others + line(1) + b"\n")
        self.update()
        self.assertEqual(self.content(), others)

    def test_a_last_line_without_a_newline_gets_one_only_when_a_line_follows(self):
        self.put(MANAGEMENT)
        before = os.stat(self.file).st_ino
        self.update()
        self.assertEqual((self.content(), os.stat(self.file).st_ino), (MANAGEMENT, before))
        self.update(1)
        self.assertEqual(self.content(), MANAGEMENT + b"\n" + line(1) + b"\n")
        self.put(MANAGEMENT + b"\n" + line(1))
        before = os.stat(self.file).st_ino
        self.update(1)
        self.assertEqual(os.stat(self.file).st_ino, before)
        self.update(2)
        self.assertEqual(self.content(), MANAGEMENT + b"\n" + line(2) + b"\n")

    def test_keeps_the_permissions_of_an_existing_file(self):
        self.put(MANAGEMENT + b"\n", mode=0o644)
        before = os.stat(self.file)
        self.update(1)
        after = os.stat(self.file)
        self.assertNotEqual(after.st_ino, before.st_ino)
        self.assertEqual(stat.S_IMODE(after.st_mode), 0o644)

    def test_never_writes_through_a_link(self):
        os.mkdir(self.folder)
        outside = os.path.join(self.home, "outside")
        with open(outside, "wb") as target:
            target.write(MANAGEMENT + b"\n")
        os.symlink(outside, self.file)
        self.assertEqual(self.refusal(lambda: self.update(1)), "link")
        self.assertEqual(self.refusal(self.update), "link")
        self.assertTrue(os.path.islink(self.file))
        with open(outside, "rb") as source:
            self.assertEqual(source.read(), MANAGEMENT + b"\n")
        self.assertEqual(self.leftovers(), [])

        os.unlink(self.file)
        os.rmdir(self.folder)
        elsewhere = os.path.join(self.home, "elsewhere")
        os.mkdir(elsewhere)
        os.symlink(elsewhere, self.folder)
        self.assertEqual(self.refusal(lambda: self.update(1)), "folder")
        self.assertEqual(self.refusal(self.update), "folder")
        self.assertEqual(os.listdir(elsewhere), [])

    def test_refuses_anything_but_a_regular_file(self):
        os.mkdir(self.folder)
        os.mkfifo(self.file)
        self.assertEqual(self.refusal(lambda: self.update(1)), "special")
        self.assertTrue(stat.S_ISFIFO(os.lstat(self.file).st_mode))
        os.unlink(self.file)

        os.mkdir(self.file)
        self.assertEqual(self.refusal(lambda: self.update(1)), "special")
        self.assertEqual(os.listdir(self.file), [])
        os.rmdir(self.file)
        os.rmdir(self.folder)

        with open(self.folder, "wb"):
            pass
        self.assertEqual(self.refusal(lambda: self.update(1)), "folder")
        self.assertEqual(os.stat(self.folder).st_size, 0)

    def test_refuses_a_folder_or_file_owned_by_someone_else(self):
        self.put(MANAGEMENT + b"\n")
        me = os.getuid()
        with mock.patch.object(authorized_keys.os, "getuid", return_value=me + 1):
            self.assertEqual(self.refusal(lambda: self.update(1)), "owner")
        # The folder's owner is checked first, then the file's.
        with mock.patch.object(authorized_keys.os, "getuid", side_effect=[me, me + 1]):
            self.assertEqual(self.refusal(lambda: self.update(1)), "owner")
        self.assertEqual(self.content(), MANAGEMENT + b"\n")
        self.assertEqual(self.leftovers(), [])

    def test_refuses_a_file_that_is_or_would_become_too_large(self):
        limit = authorized_keys.MAX_BYTES
        full = MANAGEMENT + b"\n" + b"#" * (limit - len(MANAGEMENT) - 2) + b"\n"
        self.assertEqual(len(full), limit)
        self.put(full + b"#")
        self.assertEqual(self.refusal(lambda: self.update(1)), "size")
        self.assertEqual(self.refusal(self.update), "size")
        self.put(full)
        self.assertEqual(self.refusal(lambda: self.update(1)), "size")
        self.assertEqual(self.update()["state"], "saved")
        self.assertEqual(self.content(), full)
        self.assertEqual(self.leftovers(), [])

    def test_rejects_requests_that_are_not_a_list_of_ed25519_keys(self):
        self.put(MANAGEMENT + b"\n" + line(1) + b"\n")
        content = self.content()
        rsa = base64.b64encode(b"\0\0\0\x07ssh-rsa" + bytes(40)).decode()
        bad_keys = [
            "ssh-ed25519 " + key(2),
            key(2) + " comment",
            key(2) + "\n",
            'no-pty,command="id" ' + key(2),
            key(2)[:-4],
            key(2) + "AAAA",
            key(2)[:-1] + "=",
            key(2)[:-1] + "-",
            rsa,
            "",
            7,
            None,
            [key(2)],
        ]
        for bad in bad_keys:
            with self.assertRaises(ValueError, msg=repr(bad)):
                self.send(request([key(1), bad]))
        with self.assertRaises(ValueError):
            self.send(request([key(2), key(2)]))
        with self.assertRaises(ValueError):
            self.send(request([key(0)] * (authorized_keys.MAX_KEYS + 1)))
        for header in [
            b'{"keys":[]}',
            b'{"keys":[]}\nextra',
            b'{"keys":[],"extra":1}\n',
            b'{"keys":"' + key(2).encode() + b'"}\n',
            b'{"keys":{}}\n',
            b"[]\n",
            b"not json\n",
            b"\n",
            b"",
            b'{"keys":[]}' + b" " * authorized_keys.HEADER_LIMIT + b"\n",
        ]:
            with self.assertRaises(ValueError, msg=repr(header[:40])):
                self.send(io.BytesIO(header))
        self.assertEqual(self.content(), content)
        self.assertEqual(self.leftovers(), [])

    def test_the_largest_request_fits_the_header(self):
        numbers = range(authorized_keys.MAX_KEYS)
        self.assertEqual(self.update(*numbers)["state"], "saved")
        self.assertEqual(self.content(), b"".join(line(number) + b"\n" for number in numbers))

    def test_a_failed_write_keeps_the_old_file_and_no_temporary(self):
        self.put(MANAGEMENT + b"\n")
        with mock.patch.object(authorized_keys.os, "fsync", side_effect=OSError("disk")):
            with self.assertRaises(OSError):
                self.update(1)
        self.assertEqual(self.content(), MANAGEMENT + b"\n")
        self.assertEqual(self.leftovers(), [])


class VerificationTests(Home):
    """A new file that lost someone else's line never stays in place."""

    def broken(self, result):
        return mock.patch.object(authorized_keys, "compose", return_value=result)

    def test_puts_the_old_file_back_when_a_line_that_was_not_ours_is_gone(self):
        original = MANAGEMENT + b"\n# note\n" + line(1) + b"\n"
        self.put(original, mode=0o640)
        for result in [
            line(2) + b"\n",
            b"# note\n" + MANAGEMENT + b"\n" + line(2) + b"\n",
            MANAGEMENT[:-1] + b"\n# note\n" + line(2) + b"\n",
            b"",
        ]:
            with self.broken(result):
                self.assertEqual(self.update(2), {"state": "reverted"})
            self.assertEqual(self.content(), original)
            self.assertEqual(stat.S_IMODE(os.stat(self.file).st_mode), 0o640)
            self.assertEqual(self.leftovers(), [])

    def test_puts_the_old_file_back_when_our_lines_are_not_the_ones_asked_for(self):
        original = MANAGEMENT + b"\n" + line(1) + b"\n"
        self.put(original)
        for result in [
            MANAGEMENT + b"\n",
            MANAGEMENT + b"\n" + line(1) + b"\n" + line(2) + b"\n",
            MANAGEMENT + b"\n" + line(3) + b"\n",
        ]:
            with self.broken(result):
                self.assertEqual(self.update(2), {"state": "reverted"})
            self.assertEqual(self.content(), original)

    def test_removes_a_new_file_that_does_not_verify(self):
        os.mkdir(self.folder)
        with self.broken(line(2) + b"\n"):
            self.assertEqual(self.update(1), {"state": "reverted"})
        self.assertEqual(os.listdir(self.folder), [])

    def test_accepts_lines_someone_else_added_meanwhile(self):
        self.put(MANAGEMENT + b"\n")
        added = MANAGEMENT + b"\nssh-rsa AAAAB3NzaC1yc2E= new\n" + line(1) + b"\n"
        with self.broken(added):
            self.assertEqual(self.update(1), {"state": "saved"})
        self.assertEqual(self.content(), added)

    def test_a_failed_restore_is_an_error_not_an_answer(self):
        self.put(MANAGEMENT + b"\n")
        real = authorized_keys.replace
        calls = []

        def replace_once(folder, data, mode):
            calls.append(data)
            if len(calls) > 1:
                raise OSError("disk")
            real(folder, data, mode)

        with self.broken(b""), mock.patch.object(authorized_keys, "replace", replace_once):
            output = io.BytesIO()
            with self.assertRaises(OSError):
                authorized_keys.update(request([key(1)]), output, self.home)
        self.assertEqual(output.getvalue(), b"")
        self.assertEqual(calls, [b"", MANAGEMENT + b"\n"])


class MainTests(Home):
    def test_answers_refusals_and_rejects_arguments(self):
        os.mkdir(self.folder)
        os.symlink("/etc/hostname", self.file)
        output = io.BytesIO()
        with mock.patch.object(authorized_keys.pwd, "getpwuid") as entry:
            entry.return_value.pw_dir = self.home
            authorized_keys.main([], request([key(1)]), output)
            self.assertEqual(
                json.loads(output.getvalue()), {"state": "refused", "reason": "link"}
            )
            os.unlink(self.file)
            output = io.BytesIO()
            authorized_keys.main([], request([key(1)]), output)
            self.assertEqual(json.loads(output.getvalue()), {"state": "saved"})
            self.assertEqual(self.content(), line(1) + b"\n")
            with self.assertRaises(ValueError):
                authorized_keys.main(["set"], request([]), io.BytesIO())
        self.assertEqual(self.content(), line(1) + b"\n")


def current_umask():
    mask = os.umask(0)
    os.umask(mask)
    return mask


if __name__ == "__main__":
    unittest.main()
