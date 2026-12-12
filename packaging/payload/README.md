# Tonans for Windows x64

Version 0.1.0 ships as an unsigned command-line program. Run a microgrid scenario from Command Prompt or open the local interface using the link Tonans prints. This ZIP has no desktop window or installer.

## Verify the download first

Use the ZIP and matching `.sha256` file from the Tonans release on GitHub. Open PowerShell in the download directory.

```powershell
Get-FileHash .\tonans-0.1.0-windows-x64.zip -Algorithm SHA256
```

Compare the full hash with `tonans-0.1.0-windows-x64.zip.sha256`. Stop if they differ. A match checks the download against that file. Windows still cannot verify the publisher of an unsigned program. If SmartScreen blocks it or you are unsure of the source, leave it blocked.

Extract the verified ZIP to a folder you own. Tonans needs no administrator rights. From PowerShell in the extracted folder, check the files against `SHA256SUMS.txt`.

```powershell
Get-Content .\SHA256SUMS.txt | ForEach-Object {
  $digest, $name = $_ -split '\s\s', 2
  $actual = (Get-FileHash $name -Algorithm SHA256).Hash.ToLower()
  "{0}  {1}" -f $(if ($actual -eq $digest) { 'ok  ' } else { 'BAD ' }), $name
}
```

Every line should say `ok`. Stop on a missing file, an error or a `BAD` result.

## Run a first comparison

In Command Prompt, change to the extracted folder and run the sample.

```bat
Tonans.exe run --project "Demo - Riverside Works"
```

On first launch Tonans imports the Riverside Works CSV through the same checks it applies to your data. The command compares three scenarios and writes an export bundle. Open `report.html` to compare imports, peak demand and battery charge over time.

To work interactively, run `Tonans.exe` and open the printed link. The server listens only on `127.0.0.1`, on a port Windows chooses. Keep the link private. Its token controls this session until the server stops. By default, Tonans omits the link from captured output.

```bat
Tonans.exe --workspace D:\Work\Tonans
Tonans.exe --help
```

## Compare your own scenarios

1. Create a project and set the site's time zone.
2. Import a CSV. Map the load column and its units, then add critical load, generation, prices, temperature or demand-charge periods as needed. Correct any flagged rows before continuing. Duplicate timestamps, ambiguous daylight-saving times, `NaN` and critical load above total load all stop the import.
3. Enter battery and inverter limits, reserve, efficiencies, degradation, outage windows, tariffs and costs. Check each unit.
4. Run the baseline and candidate policies. Compare grid exchange, losses, curtailment, unmet critical load, outage duration and costs.
5. Vary capacity, power, reserve, tariff or degradation to see which assumptions change the result. Export the HTML report, CSV and JSON files. The provenance manifest records hashes, versions, assumptions, warnings and limits.

**Each result is a planning estimate for human review.** Ask a qualified engineer to review it before buying equipment or making design decisions. The single-bus model follows named rules interval by interval with no foresight or optimisation. It cannot certify safety, design protection, assess interconnection or AC power flow, size conductors, calculate short-circuit duty or guarantee savings. It never controls equipment. See `MODEL.md` for the full limits.

## Files and privacy

The default workspace is `%LOCALAPPDATA%\Draconitic Labs\Tonans`. It holds JSON projects and exports. Use `--workspace` to move future work to another folder, or `--out` with `run` for a separate export destination.

Tonans serves the interface from the executable. It sends no telemetry and checks for no updates. Removing the program leaves your files in place. Back up any projects you want to keep before deleting the workspace. See `PRIVACY.md` for the file locations.

## Licence and support

`LICENSE` contains the Apache License 2.0. `SBOM.cdx.json` lists components in CycloneDX format and `NOTICES.md` contains third-party licences.

For support, contact `support@draconitic.com`. Review `provenance.json` before sharing it to identify a run. Keep project data and session links private.
