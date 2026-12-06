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
</table>

# consolidator
A core lightning plugin to automatically consolidate your UTXO's.

* [Installation](#installation)
* [Building](#building)
* [Command documentation](#command-documentation)
* [Important notes](#important-notes)
* [Options](#options)

# Installation
For general plugin installation instructions see the plugins repo [README.md](https://github.com/lightningd/plugins/blob/master/README.md#Installation)

Release binaries for
* x86_64-linux
* armv7-linux (Raspberry Pi 32bit)
* aarch64-linux (Raspberry Pi 64bit)
* universal-apple-darwin (macOS)

can be found on the [release](https://github.com/daywalker90/consolidator/releases) page. If you are unsure about your architecture you can run ``uname -m``.


# Building
You can build the plugin yourself instead of using the release binaries.
First clone the repo:

``git clone https://github.com/daywalker90/consolidator.git``

Install a recent rust version ([rustup](https://rustup.rs/) is recommended) and ``cd`` into the ``consolidator`` folder, then:

``cargo build --release``

After that the binary will be here: ``target/release/consolidator``

Note: Release binaries are built using the ``optimized`` profile.

# Command documentation

:warning: All feerates used in this plugin are *perkb* aka `(sat/vbyte)*1000`

* ``consolidate`` [*feerate*] [*min_utxos*]

Consolidate UTXOs now at `feerate` (in `perkb`). If you omit `feerate`, the plugin uses CLN's `blockcount:6` feerate. Set `min_utxos` to the minimum number of UTXOs to consolidate (default: `10`). Returns a JSON object with `num_utxos_consolidating`, `tx`, and `txid`.
* ``consolidate-below`` *feerate* [*min_utxos*] 

Start a background task that checks CLN's `blockcount:6` feerate every `consolidator-interval` seconds (default: `3600`, 1 hour). When `blockcount:6` drops below `feerate` (in `perkb`), the task consolidates UTXOs once. The transaction uses `blockcount:6` multiplied by `consolidator-feemulti` (default: `1.1`), clamped to CLN's acceptable feerate range. Because of this multiplier, the transaction feerate can exceed `feerate`. Set `min_utxos` to the minimum number of UTXOs to consolidate (default: `10`). Returns `{"result": "OK"}` when the task starts. Check your logs for status updates or errors.
* ``consolidate-cancel`` 

Cancel the running background task started by ``consolidate-below``

# Important notes

* Consolidator only considers UTXO's that are:
* * CONFIRMED
* * NOT RESERVED
* * Greater in value than the fee they would cause (using 70 bytes for input size).
* Consolidator will leave the smallest available UTXO that is greater than CLN's ``min-emergency-msat`` value untouched (this is because the withdraw command used by the plugin would just create an extra UTXO for the emergency reserve again)

# Options

* ``consolidator-interval`` *interval_secs*
* * Interval the background task from ``consolidate-below`` uses to check the feerate. Defaults to 3600 (1 hour)
* ``consolidator-feemulti``
* * Fee multiplier used for the feerate of the actual tx of ``consolidate-below``. Is only applied to the actual tx, not during the feerate check. Use this to adjust your time preference of the consolidation tx confirmation. Keep in mind that CLN likes to naturally overshoot the actual feerate a little. Defaults to ``1.1``
* ``consolidator-persist``
* * Set this for ``consolidate-below`` to be persistent through plugin/node restarts. Default is ``false``
