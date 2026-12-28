#!/usr/bin/env python3
"""Append an ECDSA P-256 signature to an OTA image. The format is described in core/src/signature.rs."""

import argparse
from pathlib import Path
import subprocess

MAGIC = b"M21SIG1"
MAX_SIGNATURE = 72


def openssl(*args):
    result = subprocess.run(["openssl", *map(str, args)], stdout=subprocess.PIPE, check=False)
    if result.returncode != 0:
        raise ValueError(f"openssl {args[0]} failed")
    return result.stdout


def sign(image, key, public_key):
    if openssl("pkey", "-in", key, "-pubout", "-outform", "DER") != public_key.read_bytes():
        raise ValueError(f"{key} does not match {public_key}, which is built into the firmware")
    data = image.read_bytes()
    if data.endswith(MAGIC):
        raise ValueError(f"{image} is already signed")
    signature = openssl("dgst", "-sha256", "-sign", key, image)
    if not 0 < len(signature) <= MAX_SIGNATURE:
        raise ValueError("Unexpected signature size. Use a P-256 key")
    with image.open("ab") as output:
        output.write(signature.ljust(MAX_SIGNATURE, b"\0") + bytes([len(signature)]) + MAGIC)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("key", type=Path, help="private key in PEM format")
    parser.add_argument("public_key", type=Path, help="public key in DER format")
    args = parser.parse_args()
    try:
        sign(args.image, args.key, args.public_key)
    except (OSError, ValueError) as error:
        parser.exit(1, f"Signing failed: {error}\n")
    print(f"{args.image}: signed")


if __name__ == "__main__":
    main()
