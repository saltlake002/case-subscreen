"""Offline OTA regression tests. No hardware or serial handles are used."""
import contextlib
import io
import sys
import unittest
from unittest.mock import patch

import ota_usb_flash as ota


class Port:
    def __init__(self, *chunks):
        self.chunks = list(chunks)

    def __enter__(self):
        return self

    def __exit__(self, *args):
        pass

    def reset_input_buffer(self):
        pass

    reset_output_buffer = flush = reset_input_buffer

    def write(self, data):
        return len(data)

    @property
    def in_waiting(self):
        return len(self.chunks[0])

    def read(self, n):
        chunk = self.chunks.pop(0)
        if len(chunk) > n:
            self.chunks.insert(0, chunk[n:])
        return chunk[:n]


class OtaTests(unittest.TestCase):
    def test_all_split_positions(self):
        wire = b"$OTA_ACK,4096\r\n$OTA_OK,ota_1\n"
        for i in range(len(wire) + 1):
            port = Port(wire[:i], wire[i:])
            for want in ("$OTA_ACK,4096", "$OTA_OK,ota_1"):
                self.assertEqual(ota.read_line_matching(port, ("$OTA_",), 1), want)

    def simulate(self, pong, target="ota_1", ack=None):
        size = 4096
        first = Port(b"$PONG,case-subscreen,440x1920,v4.0,ota_0\n",
                     b"$OTA_READY,4096,ota_1\n",
                     f"$OTA_ACK,{ack or size}\n$OTA_OK,{target}\n".encode())
        log = io.StringIO()
        with patch.object(sys, "argv", ["ota", "-p", "mock", "-f", __file__]), \
                patch("builtins.open", return_value=io.BytesIO(bytes(size))), \
                patch.object(ota.serial, "Serial", side_effect=[first, Port(pong)]), \
                patch.object(ota.time, "sleep"), contextlib.redirect_stdout(log), \
                contextlib.redirect_stderr(log):
            code = ota.main()
        self.assertEqual("二次验槽通过" in log.getvalue(), code == 0)
        return code

    def test_boot_verification(self):
        for suffix, code in [(b"v4.0,ota_1,M2", 0), (b"v4.0,ota_0", 6),
                             (b"v1.1", 7), (b"v4.0,", 7)]:
            with self.subTest(suffix=suffix):
                self.assertEqual(self.simulate(b"$PONG,case-subscreen,440x1920," + suffix + b"\n"), code)
        self.assertEqual(self.simulate(b"$PONG,other,440x1920,v4.0,ota_1\n"), 7)

    def test_wrong_slot_and_ack(self):
        self.assertEqual(self.simulate(b"", target="ota_0"), 5)
        self.assertEqual(self.simulate(b"", target=""), 5)
        self.assertEqual(self.simulate(b"", ack=1), 4)


if __name__ == "__main__":
    unittest.main()
