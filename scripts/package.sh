#!/bin/sh
# Builds dist/zx.exe and its installer, dist/zx-setup.exe.
set -eu
sh scripts/build.sh
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
makensis -V2 -WX -INPUTCHARSET UTF8 "-DVERSION=$version" -DEXE=../dist/zx.exe -DOUTPUT=../dist/zx-setup.exe assets/installer.nsi
ls -l dist/zx-setup.exe
