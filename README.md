# Tonans

How much of a site's critical load could a battery serve during an outage? Tonans uses your interval data to compare storage, generation and tariff scenarios against a baseline. It runs on your machine and exports the assumptions, warnings and input hashes with each report.

**[Run it in your browser](https://draconitic.com/tonans/run/)**, with nothing to install. It opens on a finished example, and your own files stay in the browser.

[![Tonans comparing three battery scenarios: costs, peak import and state of charge](docs/images/results.png)](https://draconitic.com/tonans/run/)

**Treat the results as planning estimates for human review.** The [single-bus model](docs/MODEL.md) accounts for energy one interval at a time. It follows the dispatch rule you choose, without controlling equipment or finding an optimum. It cannot establish AC power flow, protection or interconnection requirements, battery life or guaranteed savings.

## Choose a download

[Version 0.1.0](https://github.com/draconitic-labs/tonans/releases/tag/v0.1.0) is the first binary release. The desktop packages open a native window. The command-line packages can run a project without one.

| System | Interface | File |
| --- | --- | --- |
| Ubuntu 22.04+ or Debian 12+, x86_64 | Desktop | `Tonans_0.1.0_amd64.deb` |
| Fedora, x86_64 | Desktop | `Tonans-0.1.0-1.x86_64.rpm` |
| Linux, x86_64 with glibc 2.34+ | Command line | `tonans-0.1.0-linux-x86_64.tar.gz` |
| Windows x64 | Command line | `tonans-0.1.0-windows-x64.zip` |

**All downloads are unsigned.** Get the checksums from the same [release](https://github.com/draconitic-labs/tonans/releases). A matching hash checks the file against the published copy. It cannot authenticate the publisher.

On Linux, put `SHA256SUMS` beside your download and check that its filename reports `OK`.

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

On Windows, compare the ZIP's SHA-256 with `tonans-0.1.0-windows-x64.zip.sha256`. See the [Windows guide](packaging/payload/README.md) for PowerShell commands and the checks inside the archive.

## Run the Riverside Works example

### Linux desktop

On Debian or Ubuntu, install the local package with its dependencies, including WebKitGTK.

```sh
sudo apt install ./Tonans_0.1.0_amd64.deb
```

On Fedora, use the RPM.

```sh
sudo dnf install ./Tonans-0.1.0-1.x86_64.rpm
```

Start Tonans from the applications menu or run `tonans-desktop`. Open **Demo - Riverside Works**, run the scenarios and compare peak demand and grid imports. Export the report to see which assumptions produced each result.

To remove the app, run `sudo apt remove tonans` or `sudo dnf remove tonans`. Your projects stay in the [workspace](docs/PRIVACY.md).

### Linux command line

Extract the archive and run the project directly.

```sh
tar -xzf tonans-0.1.0-linux-x86_64.tar.gz
./tonans-0.1.0-linux-x86_64/tonans --help
./tonans-0.1.0-linux-x86_64/tonans run --project "Demo - Riverside Works"
```

The demo compares three scenarios and writes an HTML report, CSV tables, JSON results, provenance and checksums to the workspace's `exports/` directory. Use `--out <DIR>` to choose another destination.

### Windows command line

After verification, extract the ZIP to a folder you own. Open Command Prompt there and run the example as a regular user.

```bat
Tonans.exe run --project "Demo - Riverside Works"
```

## How the interface works

Running `tonans` alone starts a server on `127.0.0.1` and prints a link in your terminal. Open it yourself. Keep the link private because its token grants access until the server stops. Captured output omits the link unless you pass `--print-link`.

The desktop app runs the same server in-process. [Wisp](https://github.com/draconitic-labs/wisp) and [wisp-webview](https://github.com/draconitic-labs/wisp-webview) display the interface through the system web engine. Closing the window stops the app. All assets are embedded, and Tonans makes no outbound connections.

## Memory for large projects

**Save your work before a large run or export.** Each window runs one job at a time. If memory runs out, the process stops and that window loses unsaved edits. Saved files stay intact.

Memory grows with the number of intervals multiplied by the scenario count.

| Example | Free memory beyond the window |
| --- | --- |
| One year of hourly data, three scenarios | About 160 MB |
| One year at five-minute intervals, four scenarios (420,480 rows, the limit) | About 2.6 GB |

The largest example ran with a 3.5 GiB address-space limit and failed at 3 GiB.

## Build and test

The repository pins Rust 1.96.1. On Linux the window loads WebKitGTK 4.1 and GTK 3 at startup. The installer lists missing runtime packages. To run from source without installing, use the following command.

```sh
cargo run --release --locked -p tonans-desktop
```

For a per-user installation under `~/.local`, run `scripts/install-desktop.sh`. Its `--uninstall` option removes only files the script recognises.

Run the workspace tests from the repository root.

```sh
cargo test --workspace --all-targets --locked
```

### Windows and release packaging

CI builds the full Windows workspace with MSVC. The Windows ZIP uses llvm-mingw and includes only the command-line program. Replace `<llvm-mingw>` with its installation directory before running these checks in PowerShell.

```powershell
$env:PATH="$env:USERPROFILE\.cargo\bin;<llvm-mingw>\bin;$env:PATH"
cargo +1.96.1-x86_64-pc-windows-gnullvm test -p tonans-core -p tonans-app --all-targets --locked
cargo +1.96.1-x86_64-pc-windows-gnullvm clippy -p tonans-core -p tonans-app --all-targets --locked -- -D warnings
```

The following scripts build, verify and smoke-test the ZIP locally. They leave it unpublished.

```powershell
.\packaging\package.ps1
.\packaging\verify-package.ps1
.\packaging\smoke.ps1
```

The [release workflow](.github/workflows/release.yml) also runs [Linux packaging](packaging/linux/package.sh) on Ubuntu 22.04, builds the DEB, RPM and tarball, generates notices with `cargo-about` and runs the extracted binaries. Tag builds draft a release with the packages and `SHA256SUMS`.

## What was verified

The [release checklist](docs/RELEASE-CHECKLIST.md) records a complete native Linux walkthrough on November 4, 2026, from CSV import through export and reopening the saved project. **The Windows desktop window has not been run.**

The [benchmark](docs/BENCHMARK.md) replays one normalised battery-state case at SSC revision `86cf2e0a3de4f7dae1134ad3fa22492e2f1b3832`. Its result covers that calculation alone. It gives no certification, endorsement or assurance of SAM or SSC parity.

See the [product specification](PRODUCT-SPEC.md), [engineering contract](AGENTS.md), [architecture](docs/ARCHITECTURE.md), [security model](docs/SECURITY.md) and [changelog](CHANGELOG.md).

## Licence and support

Tonans uses the [Apache License 2.0](LICENSE). Third-party components keep their own licences, including the SIL Open Font License for the embedded [Barlow font](crates/tonans-app/ui/fonts).

Contact `support@draconitic.com`.
