// CI-UPGRADE-COMMAND: quote the Node path for the selected shell and preserve its exit code.
export function contentCheckCommand(binary, platform = process.platform) {
  if (platform === 'win32') return "& '" + binary.replaceAll("'", "''") + "' tests/delivery.test.cjs; exit $LASTEXITCODE";
  return "'" + binary.replaceAll("'", "'\\''") + "' tests/delivery.test.cjs";
}
