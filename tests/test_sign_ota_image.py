from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "sign_ota_image.py"
IMAGE = bytes(range(256)) * 20


def run(*args):
    return subprocess.run([str(arg) for arg in args], capture_output=True)


class SignOtaImageTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.image = self.root / "firmware.bin"
        self.image.write_bytes(IMAGE)
        self.key, self.public = self.make_key("a")

    def make_key(self, name):
        key, public = self.root / f"{name}.pem", self.root / f"{name}.der"
        run("openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", key)
        run("openssl", "pkey", "-in", key, "-pubout", "-outform", "DER", "-out", public)
        return key, public

    def sign(self, key, public):
        return run(sys.executable, SCRIPT, self.image, key, public)

    def test_appends_a_verifiable_80_byte_trailer(self):
        self.assertEqual(self.sign(self.key, self.public).returncode, 0)
        signed = self.image.read_bytes()
        self.assertEqual(signed[:-80], IMAGE)
        trailer = signed[-80:]
        self.assertEqual(trailer[73:], b"M21SIG1")
        signature, original = self.root / "signature", self.root / "original"
        signature.write_bytes(trailer[:trailer[72]])
        self.assertEqual(trailer[trailer[72]:72], bytes(72 - trailer[72]))
        verify = ("openssl", "dgst", "-sha256", "-keyform", "DER", "-verify", self.public, "-signature", signature)
        original.write_bytes(IMAGE)
        self.assertEqual(run(*verify, original).returncode, 0)
        original.write_bytes(IMAGE[:-1])
        self.assertNotEqual(run(*verify, original).returncode, 0)

    def test_refuses_to_sign_twice_or_with_the_wrong_key(self):
        other_key, _ = self.make_key("b")
        self.assertEqual(self.sign(other_key, self.public).returncode, 1)
        self.assertEqual(self.image.read_bytes(), IMAGE)
        self.assertEqual(self.sign(self.key, self.public).returncode, 0)
        signed = self.image.read_bytes()
        self.assertEqual(self.sign(self.key, self.public).returncode, 1)
        self.assertEqual(self.image.read_bytes(), signed)


if __name__ == "__main__":
    unittest.main()
