"""Writes zips.txt: the same four files, packed by the programs people pack them
with. Run it on a Mac, and only to change the cases:

    python3 crates/atlas_gate/tests/data/make_zips.py > crates/atlas_gate/tests/data/zips.txt

A line is the name of the program and the archive in hexadecimal.
"""
import io
import os
import pathlib
import subprocess
import tempfile
import zipfile

FILES = {
    "land.shp": b"here and there " * 20,
    "land.dbf": bytes(i * i * 7 % 251 for i in range(300)),
    "empty": b"",
    "more/land.shp": b"another one",
}


class Pipe(io.BytesIO):
    """Something that cannot go back."""

    def seekable(self):
        return False

    def seek(self, *_):
        raise io.UnsupportedOperation

    def tell(self):
        raise io.UnsupportedOperation


def python(target):
    with zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in FILES.items():
            z.writestr(zipfile.ZipInfo(name, (2026, 1, 1, 0, 0, 0)), data, zipfile.ZIP_DEFLATED)
    return target.getvalue()


with tempfile.TemporaryDirectory() as root:
    root = pathlib.Path(root)
    there = root / "in"
    for name, data in FILES.items():
        file = there / name
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_bytes(data)
    for file in [*there.rglob("*"), there]:
        os.utime(file, (1767225600, 1767225600))

    def run(command):
        target = root / "out.zip"
        target.unlink(missing_ok=True)
        output = subprocess.run(command, shell=True, cwd=there, check=True, stdout=subprocess.PIPE).stdout
        return output or target.read_bytes()

    names = " ".join(FILES)
    archives = {
        "zip": run(f"zip -q ../out.zip {names}"),
        "zip-to-a-pipe": run(f"zip -q - {names} | cat"),
        "zip-without-compression": run(f"zip -q -0 ../out.zip {names}"),
        "ditto": run("ditto -c -k --norsrc --noextattr --noacl . ../out.zip"),
        "bsdtar": run(f"bsdtar -a -cf ../out.zip {names}"),
        "python": python(io.BytesIO()),
        "python-to-a-pipe": python(Pipe()),
    }
print("# Written by make_zips.py")
for name, archive in archives.items():
    print(name, archive.hex())
