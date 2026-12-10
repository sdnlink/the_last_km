"""Exercise the mappings retained by a running private-loader desktop process."""
import importlib.util
import mmap
from pathlib import Path
import tempfile
import unittest


SPEC = importlib.util.spec_from_file_location(
    'desktop_publish', Path(__file__).resolve().parents[1] / 'tools/publish-desktop-binary.py')
PUBLISH = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PUBLISH)


class DesktopBinaryPublicationTests(unittest.TestCase):
    def test_running_mapping_keeps_old_bytes_when_shorter_binary_is_published(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            source, destination = root / 'candidate', root / 'core'
            original = b'old executable page' * 4096
            destination.write_bytes(original)
            source.write_bytes(b'new executable')
            source.chmod(0o755)
            with destination.open('rb') as old:
                inode = destination.stat().st_ino
                with mmap.mmap(old.fileno(), 0, access=mmap.ACCESS_READ) as mapping:
                    PUBLISH.publish(source, destination)
                    self.assertNotEqual(destination.stat().st_ino, inode)
                    self.assertEqual(mapping[:], original)
                    self.assertEqual(old.read(), original)
            self.assertEqual(destination.read_bytes(), source.read_bytes())
            self.assertEqual(destination.stat().st_mode & 0o777, 0o755)
            self.assertEqual(sorted(p.name for p in root.iterdir()), ['candidate', 'core'])

    def test_failed_copy_preserves_current_executable_and_removes_temporary_file(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            destination = root / 'core'
            destination.write_bytes(b'current executable')
            with self.assertRaises(FileNotFoundError):
                PUBLISH.publish(root / 'missing', destination)
            self.assertEqual(destination.read_bytes(), b'current executable')
            self.assertEqual(list(root.iterdir()), [destination])
