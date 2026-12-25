#!/usr/bin/env python3
"""Create a deterministic .tar.gz for a release directory.

Usage: make-release-tar.py <parent-dir> <bundle-name> <output.tar.gz>

File order, modes, ownership and timestamps (SOURCE_DATE_EPOCH, default 0) are
normalized so two builds from the same inputs produce identical archives.
"""
import gzip
import os
import pathlib
import stat
import sys
import tarfile


def add_path(tar, path, arcname, epoch):
    info = tarfile.TarInfo(name=arcname)
    stat_result = path.lstat()
    info.mtime = epoch
    info.uid = 0
    info.gid = 0
    info.uname = ""
    info.gname = ""
    if path.is_symlink():
        info.type = tarfile.SYMTYPE
        info.mode = 0o777
        info.linkname = os.readlink(path)
        tar.addfile(info)
        return
    if path.is_dir():
        info.type = tarfile.DIRTYPE
        info.mode = 0o755
        tar.addfile(info)
        for child in sorted(path.iterdir(), key=lambda item: item.name):
            add_path(tar, child, f"{arcname}/{child.name}", epoch)
        return
    info.type = tarfile.REGTYPE
    info.mode = stat.S_IMODE(stat_result.st_mode) & 0o777
    info.size = stat_result.st_size
    with open(path, "rb") as handle:
        tar.addfile(info, handle)


def main():
    if len(sys.argv) != 4:
        print("usage: make-release-tar.py <parent-dir> <name> <output.tar.gz>", file=sys.stderr)
        return 2
    parent = pathlib.Path(sys.argv[1])
    name = sys.argv[2]
    output = pathlib.Path(sys.argv[3])
    source = parent / name
    if not source.is_dir():
        print(f"make-release-tar: missing directory {source}", file=sys.stderr)
        return 1
    epoch = int(os.environ.get("SOURCE_DATE_EPOCH", "0"))
    with open(output, "wb") as raw:
        with gzip.GzipFile(filename="", mode="wb", fileobj=raw, compresslevel=9, mtime=epoch) as gz:
            with tarfile.open(fileobj=gz, mode="w", format=tarfile.GNU_FORMAT) as tar:
                add_path(tar, source, name, epoch)
    return 0


if __name__ == "__main__":
    sys.exit(main())
