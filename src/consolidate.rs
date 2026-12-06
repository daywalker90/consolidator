use std::{path::Path, str::FromStr, time::Duration};

use anyhow::anyhow;
use bitcoin::{ScriptBuf, hashes::sha256::Hash as Sha256};
use cln_plugin::Plugin;
use cln_rpc::{
    ClnRpc,
    model::{
        requests::{
            DatastoreMode,
            DatastoreRequest,
            DeldatastoreRequest,
            FeeratesRequest,
            FeeratesStyle,
            ListdatastoreRequest,
            ListfundsRequest,
            NewaddrAddresstype,
            NewaddrRequest,
            WithdrawRequest,
        },
        responses::ListfundsOutputsStatus,
    },
    primitives::{AmountOrAll, Feerate, Outpoint},
};
use serde_json::json;
use tokio::{task, time};

use crate::{
    ActiveJob,
    OPT_CONSOLIDATE_FEE_MULTI,
    OPT_CONSOLIDATE_INTERVAL,
    OPT_CONSOLIDATE_PERSIST,
    OPT_FEE_BLOCKCOUNT,
    PluginState,
    parse::{get_blockcount_feerate, parse_consolidate_args, parse_consolidate_below_args},
};

/// Bitcoin Core's `MAX_STANDARD_TX_WEIGHT` (400,000 WU = 100,000 vbytes).
const MAX_STANDARD_TX_WEIGHT: usize = 400_000;
/// Worst-case non-input transaction weight:
/// version (16) + segwit marker/flag (2) + 3-byte input count varint (12)
/// + 1-byte output count varint (4) + P2TR destination output (172)
/// + possible P2TR emergency-reserve change output (172) + locktime (16) = 394 WU.
const TX_BASE_WEIGHT: usize = 394;

fn compact_size_len(n: usize) -> usize {
    match n {
        0..=252 => 1,
        253..=0xffff => 3,
        0x1_0000..=0xffff_ffff => 5,
        _ => 9,
    }
}

/// Conservative upper-bound input weight (in weight units) derived from the
/// UTXO's `scriptPubKey` (and optional `redeemscript`), keeping the resulting
/// consolidation transaction within `MAX_STANDARD_TX_WEIGHT`.
fn estimate_input_weight(scriptpubkey_hex: &str, redeemscript_hex: Option<&str>) -> usize {
    // Non-witness input fields: prevout txid (32) + vout (4) + scriptSig len (1) + sequence (4) = 41 bytes.
    const BASE_INPUT_WEIGHT: usize = 41 * 4;
    // Witness item count (1) + max ECDSA DER sig (1 + 73) + compressed pubkey (1 + 33) = 109 WU.
    const P2WPKH_WITNESS_WEIGHT: usize = 1 + 1 + 73 + 1 + 33;

    let Ok(script) = ScriptBuf::from_hex(scriptpubkey_hex) else {
        return 600;
    };

    if script.is_p2tr() {
        // Keypath spend: witness item count (1) + push len (1) + 64-byte Schnorr sig (65 with explicit sighash).
        BASE_INPUT_WEIGHT + 1 + 1 + 65
    } else if script.is_p2wpkh() {
        BASE_INPUT_WEIGHT + P2WPKH_WITNESS_WEIGHT
    } else if script.is_p2sh() {
        // P2SH-P2WPKH: 23-byte scriptSig (1 pushbyte + 22-byte witness program) + P2WPKH witness.
        BASE_INPUT_WEIGHT + 23 * 4 + P2WPKH_WITNESS_WEIGHT
    } else if script.is_p2wsh() {
        // Witness script (e.g. anchor to_remote CSV or 2-of-2): budget item count + OP_0 dummy + up to 2 sigs + redeemscript.
        if let Some(rs_hex) = redeemscript_hex {
            let rs_len = rs_hex.len() / 2;
            BASE_INPUT_WEIGHT + 2 + 2 * (1 + 73) + compact_size_len(rs_len) + rs_len
        } else {
            440
        }
    } else if script.is_p2pkh() {
        // Legacy P2PKH: 108-byte scriptSig (max 73-byte DER sig + 33-byte pubkey + push bytes), non-witness x4.
        BASE_INPUT_WEIGHT + 108 * 4
    } else {
        600
    }
}

fn lock_conflict_err(active: ActiveJob) -> anyhow::Error {
    match active {
        ActiveJob::Consolidate => anyhow!("Already have a consolidate running!"),
        ActiveJob::ConsolidateBelow => anyhow!("Already have a consolidate-below running!"),
    }
}

pub async fn consolidate(
    plugin: Plugin<PluginState>,
    args: serde_json::Value,
) -> Result<serde_json::Value, anyhow::Error> {
    {
        let mut active = plugin.state().consolidate_lock.lock().unwrap();
        if let Some(job) = *active {
            return Err(lock_conflict_err(job));
        }
        *active = Some(ActiveJob::Consolidate);
    }

    let result = consolidate_inner(&plugin, args, &mut None).await;

    *plugin.state().consolidate_lock.lock().unwrap() = None;
    result
}

async fn consolidate_inner(
    plugin: &Plugin<PluginState>,
    args: serde_json::Value,
    cached_destination: &mut Option<String>,
) -> Result<serde_json::Value, anyhow::Error> {
    let rpc_path =
        Path::new(&plugin.configuration().lightning_dir).join(&plugin.configuration().rpc_file);
    let mut rpc = ClnRpc::new(&rpc_path).await?;
    let feerates = rpc
        .call_typed(&FeeratesRequest {
            style: FeeratesStyle::PERKB,
        })
        .await?
        .perkb
        .ok_or(anyhow!("Feerates did not return perkb object"))?;
    let (feerate, min_utxos_count) = parse_consolidate_args(&args, &feerates)?;

    let mut utxos = rpc
        .call_typed(&ListfundsRequest { spent: Some(false) })
        .await?
        .outputs;

    let raw_configs: serde_json::Value = rpc.call_raw("listconfigs", &json!({})).await?;
    let emergency_msat = raw_configs
        .get("configs")
        .ok_or(anyhow!("malformed configs response"))?
        .get("min-emergency-msat")
        .ok_or(anyhow!("min-emergency-msat field empty"))?
        .get("value_msat")
        .ok_or(anyhow!("min-emergency-msat value not found"))?
        .as_u64()
        .ok_or(anyhow!("min-emergency-msat not a number"))?;
    let mut cons_utxos: Vec<Outpoint> = Vec::new();

    utxos.sort_by_key(|u| u.amount_msat.msat());
    let mut emerg_utxo_found = false;
    let mut tx_weight = TX_BASE_WEIGHT;
    let mut weight_capped = false;
    for utxo in &utxos {
        if utxo.reserved {
            continue;
        }
        if utxo.status != ListfundsOutputsStatus::CONFIRMED {
            continue;
        }
        if emergency_msat > 0 && !emerg_utxo_found && utxo.amount_msat.msat() >= emergency_msat {
            emerg_utxo_found = true;
            continue;
        }
        if 70 * u64::from(feerate) > utxo.amount_msat.msat() {
            continue;
        }
        let input_weight = estimate_input_weight(&utxo.scriptpubkey, utxo.redeemscript.as_deref());
        let next_weight = tx_weight
            .checked_add(input_weight)
            .ok_or_else(|| anyhow!("Transaction weight overflow"))?;
        if next_weight > MAX_STANDARD_TX_WEIGHT {
            weight_capped = true;
            continue;
        }
        tx_weight = next_weight;
        cons_utxos.push(Outpoint {
            txid: Sha256::from_str(&utxo.txid)?,
            outnum: utxo.output,
        });
    }

    if cons_utxos.is_empty() || cons_utxos.len() < min_utxos_count {
        if weight_capped {
            return Err(anyhow!(
                "Cannot fit min_utxos ({}) within standard tx weight limit (max {} UTXO's fit)",
                min_utxos_count,
                cons_utxos.len()
            ));
        }
        return Err(anyhow!(
            "Not enough UTXO's to consolidate: Current:{} Wanted:>={}",
            cons_utxos.len(),
            min_utxos_count
        ));
    }

    let destination = match cached_destination {
        Some(addr) => addr.clone(),
        None => {
            let addr = rpc
                .call_typed(&NewaddrRequest {
                    addresstype: Some(NewaddrAddresstype::P2TR),
                })
                .await?
                .p2tr
                .ok_or(anyhow!("Could not get p2tr address"))?;
            cached_destination.insert(addr).clone()
        }
    };
    let withdraw = rpc
        .call_typed(&WithdrawRequest {
            feerate: Some(Feerate::PerKb(feerate)),
            minconf: None,
            utxos: Some(cons_utxos.clone()),
            destination,
            satoshi: AmountOrAll::All,
        })
        .await?;
    // log::debug!(
    //     "utxos:{:?}, feerate:{}, cons_utxos:{:?}",
    //     utxos,
    //     feerate,
    //     cons_utxos
    // );
    // log::debug!("tx:{}", withdraw.tx);
    Ok(json!({"num_utxos_consolidating":cons_utxos.len(),"tx":withdraw.tx,"txid":withdraw.txid}))
}

pub async fn consolidate_below(
    plugin: Plugin<PluginState>,
    args: serde_json::Value,
) -> Result<serde_json::Value, anyhow::Error> {
    let (feerate, min_utxos_count) = parse_consolidate_below_args(&args)?;

    let rpc_path =
        Path::new(&plugin.configuration().lightning_dir).join(&plugin.configuration().rpc_file);
    let mut rpc = ClnRpc::new(&rpc_path).await?;

    let mut cancel_rx = {
        let mut active = plugin.state().consolidate_lock.lock().unwrap();
        if let Some(job) = *active {
            return Err(lock_conflict_err(job));
        }
        *active = Some(ActiveJob::ConsolidateBelow);
        plugin.state().consolidate_cancel.send(false).unwrap();
        plugin.state().below_running.send(true).unwrap();
        plugin.state().consolidate_cancel.subscribe()
    };

    let persist = plugin.option(&OPT_CONSOLIDATE_PERSIST).unwrap();
    if persist {
        if let Err(e) = save_consolidate(&mut rpc, args.clone()).await {
            *plugin.state().consolidate_lock.lock().unwrap() = None;
            let _ = plugin.state().below_running.send(false);
            return Err(e);
        }
    }

    task::spawn(async move {
        let interval = Duration::from_secs(
            u64::try_from(plugin.option(&OPT_CONSOLIDATE_INTERVAL).unwrap()).unwrap(),
        );
        let mut first_run = true;
        let mut cached_destination: Option<String> = None;
        loop {
            if *cancel_rx.borrow_and_update() {
                log::info!("consolidate_below CANCELED");
                if persist {
                    if let Err(e) = del_consolidate(&mut rpc).await {
                        log::warn!("consolidate_below: Could not delete persisted job: {e}");
                    }
                }
                *plugin.state().consolidate_lock.lock().unwrap() = None;
                let _ = plugin.state().below_running.send(false);
                break;
            }
            if !first_run {
                tokio::select! {
                    () = time::sleep(interval) => {},
                    _ = cancel_rx.changed() => continue,
                }
            }
            first_run = false;

            let feerates_resp = match rpc
                .call_typed(&FeeratesRequest {
                    style: FeeratesStyle::PERKB,
                })
                .await
            {
                Ok(resp) => resp,
                Err(e) => {
                    log::info!("consolidate_below: Could not get feerates: {e}");
                    if let Ok(new_rpc) = ClnRpc::new(&rpc_path).await {
                        rpc = new_rpc;
                    }
                    continue;
                }
            };
            let Some(feerates) = feerates_resp.perkb else {
                log::info!("consolidate_below: Feerates did not return perkb object");
                continue;
            };
            let blkcnt6_feerate = match get_blockcount_feerate(&feerates, OPT_FEE_BLOCKCOUNT) {
                Ok(fr) => fr,
                Err(e) => {
                    log::info!("consolidate_below: {e}");
                    continue;
                }
            };
            if blkcnt6_feerate < feerate {
                let fee_multi = plugin
                    .option(&OPT_CONSOLIDATE_FEE_MULTI)
                    .unwrap()
                    .parse::<f64>()
                    .unwrap();

                let min_fr = feerates.min_acceptable;
                let max_fr = feerates.max_acceptable.max(min_fr);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let target_feerate = (f64::from(blkcnt6_feerate) * fee_multi)
                    .round()
                    .clamp(f64::from(min_fr), f64::from(max_fr))
                    as u32;

                match consolidate_inner(
                    &plugin,
                    json!({"feerate": target_feerate,
                           "min_utxos": min_utxos_count}),
                    &mut cached_destination,
                )
                .await
                {
                    Ok(o) => {
                        log::info!("consolidate_below: SUCCESS: {o}");
                        if persist {
                            if let Err(e) = del_consolidate(&mut rpc).await {
                                log::warn!(
                                    "consolidate_below: Could not delete persisted job: {e}"
                                );
                            }
                        }
                        *plugin.state().consolidate_lock.lock().unwrap() = None;
                        let _ = plugin.state().below_running.send(false);
                        break;
                    }
                    Err(e) => {
                        log::info!("consolidate_below: {e}");
                    }
                }
            } else {
                log::info!(
                    "Feerate not low enough yet: \
                    Current:{blkcnt6_feerate}perkb Wanted:<{feerate}perkb"
                );
            }
        }
    });

    Ok(json!({"result":"OK"}))
}

pub async fn consolidate_cancel(
    plugin: Plugin<PluginState>,
    _args: serde_json::Value,
) -> Result<serde_json::Value, anyhow::Error> {
    plugin.state().consolidate_cancel.send(true)?;
    let mut running_rx = plugin.state().below_running.subscribe();
    let _ = running_rx.wait_for(|running| !*running).await;
    Ok(json!({"result":"Canceled"}))
}

async fn save_consolidate(rpc: &mut ClnRpc, args: serde_json::Value) -> Result<(), anyhow::Error> {
    rpc.call_typed(&DatastoreRequest {
        generation: None,
        hex: None,
        mode: Some(DatastoreMode::CREATE_OR_REPLACE),
        string: Some(args.to_string()),
        key: vec!["consolidator".to_owned(), "consolidate-below".to_owned()],
    })
    .await?;
    Ok(())
}

pub async fn del_consolidate(rpc: &mut ClnRpc) -> Result<(), anyhow::Error> {
    rpc.call_typed(&DeldatastoreRequest {
        generation: None,
        key: vec!["consolidator".to_owned(), "consolidate-below".to_owned()],
    })
    .await?;
    Ok(())
}

pub async fn load_consolidate(rpc: &mut ClnRpc) -> Result<serde_json::Value, anyhow::Error> {
    let result = rpc
        .call_typed(&ListdatastoreRequest {
            key: Some(vec![
                "consolidator".to_owned(),
                "consolidate-below".to_owned(),
            ]),
        })
        .await?;
    let str_stored = result
        .datastore
        .first()
        .ok_or_else(|| anyhow!("No consolidate job found"))?
        .string
        .clone()
        .ok_or_else(|| anyhow!("No consolidate arguments found in db"))?;
    serde_json::from_str(&str_stored).map_err(|e| anyhow!(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_weight_estimates_match_script_types() {
        // P2TR: OP_1 <32-byte key>
        let p2tr = format!("5120{}", "11".repeat(32));
        assert_eq!(estimate_input_weight(&p2tr, None), 231);
        assert_eq!((MAX_STANDARD_TX_WEIGHT - TX_BASE_WEIGHT) / 231, 1729);

        // P2WPKH: OP_0 <20-byte hash>
        let p2wpkh = format!("0014{}", "22".repeat(20));
        assert_eq!(estimate_input_weight(&p2wpkh, None), 273);
        assert_eq!((MAX_STANDARD_TX_WEIGHT - TX_BASE_WEIGHT) / 273, 1463);

        // P2SH-P2WPKH: OP_HASH160 <20-byte hash> OP_EQUAL
        let p2sh = format!("a914{}87", "33".repeat(20));
        assert_eq!(estimate_input_weight(&p2sh, None), 365);
        assert_eq!((MAX_STANDARD_TX_WEIGHT - TX_BASE_WEIGHT) / 365, 1094);

        // P2WSH with 38-byte redeemscript (e.g. CLN anchor to_remote CSV)
        let p2wsh = format!("0020{}", "44".repeat(32));
        let redeem = "aa".repeat(38);
        assert_eq!(estimate_input_weight(&p2wsh, Some(&redeem)), 353);
        assert_eq!(estimate_input_weight(&p2wsh, None), 440);

        // Legacy P2PKH: OP_DUP OP_HASH160 <20-byte hash> OP_EQUALVERIFY OP_CHECKSIG
        let p2pkh = format!("76a914{}88ac", "55".repeat(20));
        assert_eq!(estimate_input_weight(&p2pkh, None), 596);

        // Unrecognized / invalid hex falls back conservatively
        assert_eq!(estimate_input_weight("not-hex", None), 600);
    }
}
