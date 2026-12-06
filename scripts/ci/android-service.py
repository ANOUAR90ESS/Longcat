#!/usr/bin/env python3
"""Declares the run service in the APK cargo-apk built, and adds its code.

    android-service.py --apk LongCut.apk --manifest AndroidManifest.xml
                       --res RES --dex classes.dex --aapt AAPT
                       --android-jar ANDROID_JAR --out UNALIGNED.apk

A Long video run goes on with the app in the background through a
foreground service, java/RunService.java in concat-android. cargo-apk
writes no <service> into the manifest and no classes.dex into the APK -
its activity is the framework's NativeActivity, with no code of its own -
so this does both, after `cargo apk build`:

  - the manifest cargo-apk wrote (the text one, beside the APK) gets the
    service and `android:hasCode="true"`, and is packaged again with its
    resources by aapt, the way cargo-apk packaged it;
  - everything else the built APK carries - the native libraries - is
    copied over as it was, and the dex build.rs made goes in as
    classes.dex, where the system loads the service from.

For Google Play, which takes an app only when it targets the latest
Android (API 36 since 31 Aug 2026), the manifest also:

  - opts out of predictive back (`android:enableOnBackInvokedCallback`
    false): from API 36 the back key reaches an app that does not, and
    the window closes its sheets on it;
  - keeps the activity upright on a tablet too
    (PROPERTY_COMPAT_ALLOW_RESTRICTED_RESIZABILITY): from API 36 a large
    screen ignores `portrait`, and the phone shell has no wide layout;
  - with --version-code, carries that version code: Play takes each
    upload only with a code higher than the last, and cargo-apk gives
    every build of one version the same one;
  - with --version-name, carries that version name: what Play shows,
    which for the store's app need not be the workspace's version.

What comes out is unaligned and unsigned: zipalign and apksigner follow
(mobile.yml). Fails, rather than writing a second service, on a manifest
that already declares one.
"""
import argparse
import pathlib
import re
import subprocess
import sys
import tempfile
import zipfile

SERVICE = (
    '<service android:name="app.concat.editor.RunService"'
    ' android:foregroundServiceType="dataSync"'
    ' android:exported="false"/>'
)
UPRIGHT = (
    '<property android:name="android.window.PROPERTY_COMPAT_ALLOW_RESTRICTED_RESIZABILITY"'
    ' android:value="true"/>'
)


def patch(manifest: str, version_code: int | None = None, version_name: str | None = None) -> str:
    """The manifest with the service declared, the APK's code on, the
    back key kept, the activity upright, and the version code given."""
    if "RunService" in manifest:
        sys.exit("android-service: the manifest already declares the run service")
    if "</application>" not in manifest:
        sys.exit("android-service: the manifest has no </application> to declare it in")
    if re.search(r'android:hasCode="[^"]*"', manifest):
        manifest = re.sub(r'android:hasCode="[^"]*"', 'android:hasCode="true"', manifest, count=1)
    else:
        manifest = manifest.replace("<application", '<application android:hasCode="true"', 1)
    if "enableOnBackInvokedCallback" not in manifest:
        manifest = manifest.replace(
            "<application", '<application android:enableOnBackInvokedCallback="false"', 1
        )
    if version_code is not None:
        if not re.search(r'android:versionCode="[^"]*"', manifest):
            sys.exit("android-service: the manifest has no versionCode to set")
        manifest = re.sub(
            r'android:versionCode="[^"]*"', f'android:versionCode="{version_code}"', manifest, count=1
        )
    if version_name:
        if not re.fullmatch(r"[0-9A-Za-z.\-]+", version_name):
            sys.exit(f"android-service: {version_name!r} is not a version name")
        if not re.search(r'android:versionName="[^"]*"', manifest):
            sys.exit("android-service: the manifest has no versionName to set")
        manifest = re.sub(
            r'android:versionName="[^"]*"', f'android:versionName="{version_name}"', manifest, count=1
        )
    return manifest.replace("</application>", SERVICE + UPRIGHT + "</application>", 1)


def version_code(tag: str) -> int | None:
    """The version code for a release tag, rising with every release:
    v0.2.8-alpha.57 is 100208057, v0.2.8 itself 100208999. None for a
    ref that is no release tag. Above 16777736, the code cargo-apk gave
    every build of 0.2.8, so a phone takes the next one as an update."""
    found = re.fullmatch(r"v(\d+)\.(\d+)\.(\d+)(?:-[a-z]+\.(\d+))?", tag)
    if not found:
        return None
    major, minor, patch_, pre = found.groups()
    pre_n = 999 if pre is None else min(int(pre), 998)
    return 100_000_000 + int(major) * 10_000_000 + int(minor) * 100_000 + int(patch_) * 1_000 + pre_n


def merge(packaged: pathlib.Path, built: pathlib.Path, dex: pathlib.Path, out: pathlib.Path):
    """The newly packaged manifest and resources, everything else the built
    APK held but its signature, and the dex."""
    with zipfile.ZipFile(packaged) as fresh, zipfile.ZipFile(built) as old, zipfile.ZipFile(
        out, "w"
    ) as apk:
        names = set()
        for info in fresh.infolist():
            apk.writestr(info, fresh.read(info))
            names.add(info.filename)
        for info in old.infolist():
            name = info.filename
            if name in names or name.startswith("META-INF/") or name == "classes.dex":
                continue
            apk.writestr(info, old.read(info))
            names.add(name)
        apk.write(dex, "classes.dex", compress_type=zipfile.ZIP_DEFLATED)
        return sorted(names | {"classes.dex"})


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    for flag in ("apk", "manifest", "res", "dex", "aapt", "android-jar", "out"):
        parser.add_argument(f"--{flag}", required=True, type=pathlib.Path)
    parser.add_argument("--tag", default="", help="the release tag the version code is read from")
    parser.add_argument("--version-name", default="", help="the version name Play shows")
    args = parser.parse_args()
    code = version_code(args.tag)

    with tempfile.TemporaryDirectory() as scratch:
        scratch = pathlib.Path(scratch)
        manifest = scratch / "AndroidManifest.xml"
        manifest.write_text(patch(args.manifest.read_text(encoding="utf-8"), code, args.version_name), encoding="utf-8")
        packaged = scratch / "packaged.apk"
        subprocess.run(
            [
                str(args.aapt), "package", "-f",
                "-F", str(packaged),
                "-M", str(manifest),
                "-I", str(args.android_jar),
                "-S", str(args.res),
            ],
            check=True,
        )
        names = merge(packaged, args.apk, args.dex, args.out)

    libs = [name for name in names if name.startswith("lib/")]
    if not libs:
        sys.exit("android-service: the built APK carried no native library")
    print(f"android-service: the run service declared; {len(names)} entries, {len(libs)} libraries")
    if code is not None:
        print(f"android-service: version code {code}")
    if args.version_name:
        print(f"android-service: version name {args.version_name}")


if __name__ == "__main__":
    main()
