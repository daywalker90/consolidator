<table border="0">
  <tr>
    <td>
      <a href="https://github.com/daywalker90/consolidator/actions/workflows/latest_v26.06.yml">
        <img src="https://github.com/daywalker90/consolidator/actions/workflows/latest_v26.06.yml/badge.svg?branch=master">
      </a>
    </td>
    <td>
      <a href="https://github.com/daywalker90/consolidator/actions/workflows/master_v26.06.yml">
        <img src="https://github.com/daywalker90/consolidator/actions/workflows/master_v26.06.yml/badge.svg?branch=master">
      </a>
    </td>
  </tr>
  <tr>
    <td>
      <a href="https://github.com/daywalker90/consolidator/actions/workflows/latest_v26.12.yml">
        <img src="https://github.com/daywalker90/consolidator/actions/workflows/latest_v26.12.yml/badge.svg?branch=master">
      </a>
    </td>
    <td>
      <a href="https://github.com/daywalker90/consolidator/actions/workflows/master_v26.12.yml">
        <img src="https://github.com/daywalker90/consolidator/actions/workflows/master_v26.12.yml/badge.svg?branch=master">
      </a>
    </td>
  </tr>
</table>

# consolidator
A Core Lightning (CLN) plugin that consolidates your UTXOs automatically.

* [Installation](#installation)
* [Building](#building)
* [Command documentation](#command-documentation)
* [Important notes](#important-notes)
* [Options](#options)

# Installation
For general plugin installation steps, see the CLN plugins repository [README.md](https://github.com/lightningd/plugins/blob/master/README.md#Installation).

Download release binaries from the [release](https://github.com/daywalker90/consolidator/releases) page for these targets:

* `x86_64-linux`
* `armv7-linux` (Raspberry Pi 32-bit)
* `aarch64-linux` (Raspberry Pi 64-bit)
* `universal-apple-darwin` (macOS)

Run `uname -m` to check your system architecture.

# Building
You can build the plugin from source instead of using release binaries.

First, clone the repository:

`git clone https://github.com/daywalker90/consolidator.git`

Install a recent Rust version (we recommend [rustup](https://rustup.rs/)). Next, run `cd consolidator` and build the binary:

`cargo build --release`

The build puts the binary at `target/release/consolidator`.

Note: Release builds use the `optimized` profile.

# Command documentation

:warning: All feerates in this plugin use `perkb` units (`(sat/vbyte)*1000`).

* `consolidate` [*feerate*] [*min_utxos*]

Consolidate UTXOs now at `feerate` (in `perkb`). If you omit `feerate`, the plugin uses CLN's `blockcount:6` feerate. Set `min_utxos` to the minimum number of UTXOs to consolidate (default: `10`). This command returns a JSON object with `num_utxos_consolidating`, `tx`, and `txid`.
* `consolidate-below` *feerate* [*min_utxos*]

Start a background task that checks CLN's `blockcount:6` feerate every `consolidator-interval` seconds (default: `3600`, 1 hour). When `blockcount:6` drops below `feerate` (in `perkb`), the task consolidates UTXOs once. The transaction uses `blockcount:6` multiplied by `consolidator-feemulti` (default: `1.1`). The plugin clamps this value to CLN's acceptable feerate range. Because of this multiplier, the transaction feerate can be higher than `feerate`. Set `min_utxos` to the minimum number of UTXOs to consolidate (default: `10`). This command returns `{"result": "OK"}` when the task starts. Check your logs for status updates or errors.
* `consolidate-cancel`

Cancel the active `consolidate-below` background task.

# Important notes

* The plugin only selects UTXOs that are:
* * `CONFIRMED`
* * Not reserved
* * Greater than or equal in value to their estimated fee (70 bytes per input)
* When CLN's `min-emergency-msat` is greater than `0`, the plugin skips the smallest eligible UTXO with value `>= min-emergency-msat`. Otherwise, CLN's `withdraw` command creates a new UTXO for the emergency reserve.
* The plugin always sends consolidated funds to a new P2TR (Taproot) address.
* The plugin selects the smallest eligible UTXOs first. It limits inputs by estimated weight to Bitcoin's standard limit (400,000 WU / 100,000 vB). `min_utxos` must be at least `2`.
* Only one consolidation job can run at a time. The plugin rejects `consolidate` while `consolidate-below` runs. It also rejects `consolidate-below` while `consolidate` runs.

# Options

* `consolidator-interval` *interval_secs*
* * Set the interval in seconds between feerate checks for `consolidate-below`. The value must be `>= 1`. Default: `3600` (1 hour).
* `consolidator-feemulti`
* * Set the feerate multiplier for the `consolidate-below` broadcast transaction. Allowed range: `[0.3, 3.0]`. Default: `1.1`. The plugin applies this multiplier only to the broadcast transaction, not to the feerate check. The plugin clamps the resulting feerate to CLN's acceptable feerate range. Increase this value for faster confirmation. Note: CLN often sets the actual feerate slightly higher than requested.
* `consolidator-persist`
* * Keep an active `consolidate-below` task across plugin and node restarts. Default: `false`.
