import hashlib
import unittest

from turn_frames import Credentials, INTEGRITY, NONCE, REALM, USERNAME, attribute, frame, integrity_valid, observation, parse


class TurnFrameTests(unittest.TestCase):
    def test_rfc5769_public_long_term_vector(self):
        # RFC 5769 section 2.4 public test data, not application credentials.
        data = bytes.fromhex(
            '000100602112a44278ad3433c6ad72c029da412e'
            '00060012e3839ee38388e383aae38383e382afe382b90000'
            '0015001c662f2f3439396b39353464364f4c33346f4c39465354767936347341'
            '0014000b6578616d706c652e6f726700'
            '00080014f67024656dd64a3e02b8e0712e85c9a28ca89666')
        username = bytes.fromhex('e3839ee38388e383aae38383e382afe382b9')
        key = hashlib.md5(username + b':example.org:TheMatrIX', usedforsecurity=False).digest()
        self.assertTrue(integrity_valid(data, key))
        damaged = bytearray(data); damaged[-1] ^= 1
        self.assertFalse(integrity_valid(bytes(damaged), key))

    def test_challenge_then_authenticated_allocation_is_denied_without_relay(self):
        credentials = Credentials.fresh()
        request = frame(3, b'x' * 12, [(0x0019, b'\x11\0\0\0')])
        response, authenticated = credentials.reply(request)
        self.assertFalse(authenticated)
        values = {name: value for name, value, _ in parse(response)[2]}
        self.assertEqual(values[0x0009][2:4], b'\x04\x01')
        self.assertEqual(values[NONCE], credentials.nonce)
        authenticated_request = frame(3, b'y' * 12, [
            (USERNAME, credentials.username), (REALM, credentials.realm), (NONCE, credentials.nonce)], key=credentials.key)
        response, authenticated = credentials.reply(authenticated_request)
        self.assertTrue(authenticated)
        self.assertTrue(integrity_valid(response, credentials.key))
        values = {name: value for name, value, _ in parse(response)[2]}
        self.assertEqual(values[0x0009][2:4], b'\x05\x08')

    def test_wrong_credentials_duplicate_auth_and_attributes_after_integrity_are_refused(self):
        credentials = Credentials.fresh()
        attrs = [(USERNAME, credentials.username), (REALM, credentials.realm), (NONCE, credentials.nonce)]
        for changes in ([*attrs, (USERNAME, b'other')], [*attrs, (NONCE, b'other')]):
            with self.assertRaises(ValueError):
                credentials.reply(frame(3, b'x' * 12, changes, key=credentials.key))
        with self.assertRaises(ValueError):
            credentials.reply(frame(3, b'x' * 12, attrs, key=b'incorrect'))
        data = frame(3, b'x' * 12, [(INTEGRITY, b'x' * 20), *attrs])
        self.assertFalse(integrity_valid(data, credentials.key))

    def test_framing_fingerprint_and_packet_bounds_are_checked(self):
        valid = frame(3, b'x' * 12)
        damaged = bytearray(valid); damaged[-1] ^= 1
        for data in (b'', valid[:-1], valid + b'\0', bytes(damaged), b'\0' * 4097):
            with self.subTest(length=len(data)), self.assertRaises(ValueError):
                parse(data)
        with self.assertRaises(ValueError):
            frame(3, b'x' * 12, [(1, b'x' * 2048)] * 3)

    def test_packet_evidence_redacts_all_fixture_authentication_fields(self):
        credentials = Credentials.fresh()
        data = frame(3, b'x' * 12, [(USERNAME, credentials.username), (REALM, credentials.realm),
                                  (NONCE, credentials.nonce)], key=credentials.key)
        row = observation(data, True)
        redacted = bytes.fromhex(row['redacted_hex'])
        for secret in (credentials.username, credentials.password, credentials.realm, credentials.nonce):
            self.assertNotIn(secret, redacted)
        self.assertEqual(row['sha256'], hashlib.sha256(data).hexdigest())
        self.assertEqual(len(redacted), len(data))


if __name__ == '__main__':
    unittest.main()
