"""Bounded PNG transport checks; synthetic data is not native capture acceptance."""

import base64
import copy
import hashlib
import json
from pathlib import Path
import shutil
import struct
import subprocess
import unittest
import zlib

from .media_png import decode_png, encoded_png_bytes
from .media_validation import bounded
from .test_media_fixtures import observation, png


def encoded(data):
    value = base64.b64encode(data).decode("ascii")
    return {"encoding": "base64", "byteLength": len(data),
            "chunks": [value[index:index + 4096] for index in range(0, len(value), 4096)]}


def padded_png(size):
    data = bytes(png())
    body = bytes(size - len(data) - 12)
    kind = b"cmTP"
    chunk = struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    return data[:-12] + chunk + data[-12:]


def nodes(value):
    children = value.values() if isinstance(value, dict) else value if isinstance(value, list) else ()
    return 1 + sum(nodes(item) for item in children)


NODE = r"""
const fs=require('node:fs');
const source=fs.readFileSync(process.argv[1],'utf8'),size=Number(process.argv[2]);
let captures=0;
Object.defineProperty(globalThis,'navigator',{value:{mediaDevices:{getUserMedia(){captures++;throw Error('unexpected capture')}}}});
const marker='  let stream, reader;';
if(source.split(marker).length!==2)throw Error('private helper marker changed');
(async()=>{
  const helpers=await eval(source.replace(marker,'  return {encodedPng};\n'+marker))({fakeMediaAttested:true,lifecycleNonce:'c'.repeat(32)});
  const bytes=Uint8Array.from({length:Math.abs(size)},(_,index)=>(index*13+7)&255);
  try{console.log(JSON.stringify({value:helpers.encodedPng(size<0?[...bytes]:bytes),captures}))}
  catch(error){console.log(JSON.stringify({error:error.message,captures}))}
})().catch(error=>{console.error(error);process.exitCode=1});
"""


class CapturePngTransportTests(unittest.TestCase):
    def test_rgb_and_rgba_legacy_arrays_match_canonical_chunks_exactly(self):
        for channels in (3, 4):
            data = bytes(png(channels))
            with self.subTest(channels=channels):
                self.assertEqual(decode_png(list(data)), decode_png(encoded(data), expected_bytes=len(data)))
                self.assertEqual(encoded_png_bytes(encoded(data)), data)

    def test_large_actual_size_and_maximum_png_keep_every_existing_image_check(self):
        for size in (404749, 524288):
            data = padded_png(size)
            with self.subTest(size=size):
                self.assertEqual(len(data), size)
                checked = decode_png(encoded(data), expected_bytes=size)
                self.assertEqual(checked, decode_png(list(data)))
                self.assertEqual(checked["encoded_sha256"], hashlib.sha256(data).hexdigest())
                self.assertEqual(max(map(len, encoded(data)["chunks"])), 4096)

    def test_large_png_transport_passes_existing_structure_and_byte_limits(self):
        value = observation()
        target = value["sample"]["value"]["photo"]["value"]["photo"]
        data = padded_png(524288)
        target.update(bytes=len(data), png=list(data))
        self.assertGreater(nodes(value), 1000000)
        with self.assertRaisesRegex(ValueError, "structure exceeded"):
            bounded(value)
        target["png"] = encoded(data)
        self.assertLess(nodes(value), 1000000)
        self.assertLess(len(json.dumps(value, separators=(",", ":")).encode()), 4 * 1024**2)
        bounded(value)

    def test_size_is_bound_before_decoding_and_blob_length_cannot_replace_bytes(self):
        for size in (True, 0, -1, 524289, 1.0, "1"):
            value = encoded(b"f"); value["byteLength"] = size
            with self.subTest(size=size), self.assertRaises(ValueError): encoded_png_bytes(value)
        for size in (True, 0, 1, 524289):
            with self.subTest(blob=size), self.assertRaises(ValueError): decode_png(encoded(bytes(png())), size)
        with self.assertRaises(ValueError): encoded_png_bytes([True])
        with self.assertRaises(ValueError): encoded_png_bytes([0] * 524289)

    def test_noncanonical_padding_alphabet_and_chunk_shapes_fail_closed(self):
        original = encoded(bytes(range(256)) * 13)
        for failure in ("extra", "missing", "encoding", "count", "short", "oversized", "empty", "type"):
            value = copy.deepcopy(original)
            if failure == "extra": value["extra"] = False
            elif failure == "missing": value.pop("byteLength")
            elif failure == "encoding": value["encoding"] = "base64url"
            elif failure == "count": value["chunks"].append("")
            elif failure == "short": value["chunks"][0] = value["chunks"][0][:-4]
            elif failure == "oversized": value["chunks"][0] += "AAAA"
            elif failure == "empty": value["chunks"][0] = ""
            else: value["chunks"][0] = 4096
            with self.subTest(failure=failure), self.assertRaises(ValueError): encoded_png_bytes(value)
        for text in ("Zh==", "Zg__", "Zgé=", "Zg =", "===="):
            value = {"encoding": "base64", "byteLength": 1, "chunks": [text]}
            with self.subTest(text=text), self.assertRaises(ValueError): encoded_png_bytes(value)
        value = encoded(b"fff"); value["byteLength"] = 2
        with self.assertRaises(ValueError): encoded_png_bytes(value)

    def test_encoded_png_keeps_crc_dimensions_and_signature_checks(self):
        data = png(); data[-5] ^= 1
        with self.assertRaises(ValueError): decode_png(encoded(bytes(data)))
        with self.assertRaises(ValueError): decode_png(encoded(bytes(png(width=320, height=240))))
        with self.assertRaises(ValueError): decode_png(encoded(b"not a PNG"))

    def test_node_encoder_roundtrips_large_bytes_without_capture_or_oversized_strings(self):
        node = shutil.which("node")
        self.assertIsNotNone(node)
        path = Path(__file__).resolve().parents[1] / "media/renderer/probe.js"
        for size in (1, 2, 3, 3071, 3072, 3073, 404749, 524288, 0, 524289, -3):
            result = subprocess.run([node, "-e", NODE, str(path), str(size)],
                                    text=True, capture_output=True, timeout=10)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertLess(len(result.stdout.encode()), 1024**2)
            value = json.loads(result.stdout)
            with self.subTest(size=size):
                self.assertEqual(value["captures"], 0)
                if size <= 0 or size > 524288:
                    self.assertIn("exceeded the bound", value["error"])
                else:
                    expected = bytes((index * 13 + 7) & 255 for index in range(size))
                    self.assertEqual(value["value"], encoded(expected))
                    self.assertEqual(encoded_png_bytes(value["value"]), expected)


if __name__ == "__main__":
    unittest.main()
