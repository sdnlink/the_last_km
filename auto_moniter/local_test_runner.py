"""Keep checks pointing to the previous runner path executable."""

import sys
from pathlib import Path

if not __package__:
    sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from auto_monitor.local_test_runner import main, parser

if __name__ == '__main__':
    raise SystemExit(main())
