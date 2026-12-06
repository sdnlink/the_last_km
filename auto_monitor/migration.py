"""Read the historical handoff linked to a migrated console task."""

from auto_monitor.directions import Directions


def read(run):
    return Directions(run).read('migration-context.json', 2 * 1024 * 1024)
