"""Compatibility namespace for older Auto Monitor Python imports."""

from auto_monitor import __path__ as _implementation_path, __version__

__path__ = [*__path__, *_implementation_path]
