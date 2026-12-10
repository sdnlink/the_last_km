"""Replace a desktop executable without truncating a running loader's mapping."""
import argparse
import os
from pathlib import Path
import shutil
import tempfile


def publish(source, destination):
    destination = Path(destination)
    # The temporary file must share the destination filesystem for atomic rename.
    descriptor, temporary = tempfile.mkstemp(
        prefix='.' + destination.name + '-', dir=destination.parent)
    os.close(descriptor)
    try:
        shutil.copy2(source, temporary)
        with open(temporary, 'rb') as handle:
            os.fsync(handle.fileno())
        os.replace(temporary, destination)
    finally:
        if os.path.exists(temporary):
            os.unlink(temporary)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source', type=Path)
    parser.add_argument('destination', type=Path)
    args = parser.parse_args()
    publish(args.source, args.destination)
