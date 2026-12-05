#!/usr/bin/env python3
"""Makes the Android App Bundle Google Play takes out of the finished APK.

    android-bundle.py --apk LongCut.apk --aapt2 AAPT2 --bundletool BUNDLETOOL.jar
                      --out LongCut.aab

Google Play takes an app as a bundle (.aab), not as an APK. cargo-apk makes
only APKs, so the bundle is made from the APK the build already finished,
with everything in it - the manifest with the run service, the dex, the
native libraries - and nothing made again:

  - aapt2 converts the APK's binary manifest and resource table to the
    protocol-buffer form a bundle holds (`aapt2 convert`);
  - the converted APK's entries are laid out as a bundle's one module,
    base: the manifest under manifest/, the dex under dex/, the libraries,
    resources and assets where they were, anything else under root/, and
    the APK's signature left behind;
  - bundletool builds the bundle from that module, and checks it.

What comes out is unsigned: a release signs it with the upload key
(mobile.yml), which Play checks each upload against.
"""
import argparse
import pathlib
import subprocess
import sys
import tempfile
import zipfile


def place(name: str) -> str | None:
    """Where an APK entry goes in the base module; None to leave it out."""
    if name.startswith("META-INF/"):
        return None
    if name == "AndroidManifest.xml":
        return "manifest/AndroidManifest.xml"
    if name == "resources.pb":
        return "resources.pb"
    if name.startswith(("res/", "lib/", "assets/")):
        return name
    if name.endswith(".dex") and "/" not in name:
        return f"dex/{name}"
    return f"root/{name}"


def module(proto_apk: pathlib.Path, out: pathlib.Path) -> list[str]:
    """The base module, from the APK aapt2 converted."""
    placed = []
    with zipfile.ZipFile(proto_apk) as apk, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as base:
        for info in apk.infolist():
            if info.is_dir():
                continue
            where = place(info.filename)
            if where is None:
                continue
            base.writestr(where, apk.read(info))
            placed.append(where)
    return placed


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    for flag in ("apk", "aapt2", "bundletool", "out"):
        parser.add_argument(f"--{flag}", required=True, type=pathlib.Path)
    args = parser.parse_args()

    with tempfile.TemporaryDirectory() as scratch:
        scratch = pathlib.Path(scratch)
        proto = scratch / "proto.apk"
        subprocess.run(
            [str(args.aapt2), "convert", "--output-format", "proto", "-o", str(proto), str(args.apk)],
            check=True,
        )
        base = scratch / "base.zip"
        placed = module(proto, base)
        if "manifest/AndroidManifest.xml" not in placed or "resources.pb" not in placed:
            sys.exit("android-bundle: aapt2 left no proto manifest or resource table")
        libs = [name for name in placed if name.startswith("lib/")]
        if not libs:
            sys.exit("android-bundle: the APK carried no native library")
        if not any(name.startswith("dex/") for name in placed):
            sys.exit("android-bundle: the APK carried no dex, so no run service")
        args.out.unlink(missing_ok=True)
        subprocess.run(
            [
                "java", "-jar", str(args.bundletool), "build-bundle",
                f"--modules={base}",
                f"--output={args.out}",
            ],
            check=True,
        )
    print(f"android-bundle: {args.out} with {len(placed)} entries, {len(libs)} libraries")


if __name__ == "__main__":
    main()
