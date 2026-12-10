# Changelog

## [0.2.6] 2026-12-10

### Changed
- Cap consolidation transactions at Bitcoin Core's standard weight limit (400,000 WU / 100,000 vB). Estimate input weight by script type and return an error if `min_utxos` cannot fit.
- Reuse the same unused P2TR address across failed `consolidate-below` retries instead of creating a new address on every interval.
- Update `README.md`, `consolidate` RPC help, and `consolidator-persist` help text. Document optional `[feerate]`, `consolidator-feemulti`, option bounds, P2TR output, the weight limit, `min_utxos >= 2`, and job locking.
- Upgrade dependencies, including `cln-rpc` 0.8 and `cln-plugin` 0.8.

### Fixed
- Reject `min_utxos < 2` and block empty UTXO lists before calling `withdraw`. This stops `min_utxos = 0` from sweeping the wallet and stops `min_utxos = 1` from creating 1-input transactions.
- Check `consolidate-below` arguments before starting the background task and require `feerate > 0`. Invalid calls now return an error right away instead of failing in the background.
- Stop enforcing CLN's `min_acceptable` and `max_acceptable` bounds on the `consolidate-below` trigger `feerate`. High thresholds now work even when current mempool fees are low.
- Clamp the `consolidator-feemulti` broadcast feerate to CLN's `[min_acceptable, max_acceptable]` range. Multipliers below or above `1.0` no longer fail repeatedly.
- Reject unknown keys in JSON object arguments. Typos no longer fall back silently to default `feerate` or `min_utxos` values.
- Make `consolidate-cancel` wait until the `consolidate-below` task stops and cleans up before returning. Also fix a race that dropped cancellations right after `consolidate-below` started.
- Do not skip an emergency reserve UTXO when CLN's `min-emergency-msat` is `0`.
- Delete any stale `consolidate-below` entry from the datastore on startup when `consolidator-persist` is `false`. Log a warning if deleting a saved job fails.
- Log `feerates` RPC errors in `consolidate-below` and reconnect to CLN's RPC socket on failure.
- Distinguish between an active `consolidate` job and a `consolidate-below` job in the lock error message.
- Keep a user-set `CLN_PLUGIN_LOG` environment variable instead of overwriting it.
- Report `i64::MAX` instead of `u64::MAX` in the range error for `consolidator-interval`.

## [0.2.5] 2026-08-29

### Fixed
- `consolidate-cancel` no longer returns an error when no `consolidate-below` task is running. It now always returns `{"result":"Canceled"}`
- A direct `consolidate` is now refused while a `consolidate-below` task is running. It returns `Already have a consolidate-below running!`. Before, both commands could use the same UTXO's and one of them failed
- If persisting the job to the datastore fails, `consolidate-below` no longer stays in the "already running" state
- When a finished task removes its datastore entry, it no longer removes the entry of a new `consolidate-below` job

## [0.2.4] 2026-06-07

### Added
- usage info for rpc commands when using CLN's `help`

### Changed
- updated `cln-rpc` and `cln-plugin` to v0.7

## [0.2.3] 2026-03-29

### Changed
- updated `cln-rpc`, `cln-plugin` and `bitcoin` dependencies

## [0.2.2] 2025-03-11

### Added

- option `consolidator-persist` with default `False`, you can turn this on for `consolidate-below` to be persistent between plugin/node restarts

### Changed

- upgrade dependencies

## [0.2.1] 2024-12-10

### Changed

- upgrade dependencies

## [0.2.0] 2024-11-10

### Changed

- Instead of CLN's *opening* feerate (basically blockcount:12 feerate) ``consolidator`` now uses the blockcount:6 feerate for ``consolidate-below``. Because we already wait for the desired feerate in the mempool before consolidating we want the tx confirmed fast/reliable at that point.

### Added

- option ``consolidator-feemulti`` to multiply the fee for the actual tx from ``consolidate-below``. The check is stil made against CLN's blockcount:6 feerate but the tx will have this multiplier applied. Set this higher if you want an even better chance to get the tx confirmed in a timely manner. Keep in mind that CLN likes to naturally overshoot the actual feerate a little. Defaults to ``1.1`` (10%)
- some sanity checks for all option values

## [0.1.1] 2024-11-07

### Changed

- improve logging

## [0.1.0] 2024-11-07

### Added

- initial release
