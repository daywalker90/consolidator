use anyhow::{Context, Error, anyhow};
use cln_plugin::ConfiguredPlugin;
use cln_rpc::model::responses::FeeratesPerkb;

use crate::{OPT_CONSOLIDATE_FEE_MULTI, OPT_CONSOLIDATE_INTERVAL, OPT_FEE_BLOCKCOUNT, PluginState};

fn parse_raw_args(args: &serde_json::Value) -> Result<(Option<u32>, usize), Error> {
    let (feerate, min_utxos_count) = match args {
        serde_json::Value::Array(fra) => {
            if fra.len() > 2 {
                return Err(anyhow!("Too many arguments!"));
            }
            let feerate = if let Some(afr) = fra.first() {
                Some(u32::try_from(
                    afr.as_u64().ok_or(anyhow!("Not a valid feerate number"))?,
                )?)
            } else {
                None
            };
            let min_utxos_count = if let Some(muc) = fra.get(1) {
                usize::try_from(
                    muc.as_u64()
                        .ok_or(anyhow!("Not a valid number for minimum utxo count"))?,
                )?
            } else {
                10
            };
            (feerate, min_utxos_count)
        }
        serde_json::Value::Object(fro) => {
            for key in fro.keys() {
                if key != "feerate" && key != "min_utxos" {
                    return Err(anyhow!("Unknown argument: {key}"));
                }
            }
            let feerate = if let Some(ofr) = fro.get("feerate") {
                Some(u32::try_from(
                    ofr.as_u64().ok_or(anyhow!("Not a valid feerate number"))?,
                )?)
            } else {
                None
            };
            let min_utxos_count = if let Some(muc) = fro.get("min_utxos") {
                usize::try_from(
                    muc.as_u64()
                        .ok_or(anyhow!("Not a valid number for minimum utxo count"))?,
                )?
            } else {
                10
            };
            (feerate, min_utxos_count)
        }
        _ => return Err(anyhow!("Unsupported argument object")),
    };

    if min_utxos_count < 2 {
        return Err(anyhow!("min_utxos must be at least 2"));
    }

    Ok((feerate, min_utxos_count))
}

pub fn parse_consolidate_args(
    args: &serde_json::Value,
    feerates: &FeeratesPerkb,
) -> Result<(u32, usize), Error> {
    let (feerate, min_utxos_count) = parse_raw_args(args)?;
    let feerate = match feerate {
        Some(fr) => fr,
        None => get_blockcount_feerate(feerates, OPT_FEE_BLOCKCOUNT)
            .context("No feerate provided by user and no feerate provided by CLN")?,
    };

    if feerate < feerates.min_acceptable {
        return Err(anyhow!(
            "Feerate {}perkb is below min_acceptable of {}perkb",
            feerate,
            feerates.min_acceptable
        ));
    }
    if feerate > feerates.max_acceptable {
        return Err(anyhow!(
            "Feerate {}perkb is above max_acceptable of {}perkb",
            feerate,
            feerates.max_acceptable
        ));
    }

    Ok((feerate, min_utxos_count))
}

pub fn parse_consolidate_below_args(args: &serde_json::Value) -> Result<(u32, usize), Error> {
    let (feerate, min_utxos_count) = parse_raw_args(args)?;
    let feerate = feerate.ok_or_else(|| anyhow!("Missing required feerate argument"))?;
    if feerate == 0 {
        return Err(anyhow!("Feerate must be greater than 0"));
    }
    Ok((feerate, min_utxos_count))
}

pub fn check_options(
    plugin: &ConfiguredPlugin<PluginState, tokio::io::Stdin, tokio::io::Stdout>,
) -> Result<(), Error> {
    let fee_multi = plugin
        .option(&OPT_CONSOLIDATE_FEE_MULTI)
        .unwrap()
        .parse::<f64>()
        .context("Could not parse fee_multi as a decimal")?;
    if !(0.3..=3.0).contains(&fee_multi) {
        return Err(anyhow!(
            "{} outside of allowed range [0.3,3.0]",
            OPT_CONSOLIDATE_FEE_MULTI.name()
        ));
    }
    let interval = plugin.option(&OPT_CONSOLIDATE_INTERVAL).unwrap();
    if interval < 1 {
        return Err(anyhow!(
            "{} outside of valid range [1,{}]",
            OPT_CONSOLIDATE_INTERVAL.name(),
            i64::MAX
        ));
    }
    Ok(())
}

pub fn get_blockcount_feerate(feerates: &FeeratesPerkb, blockcount: u32) -> Result<u32, Error> {
    for estimate in &feerates.estimates {
        if estimate.blockcount == blockcount {
            return Ok(estimate.feerate);
        }
    }

    Err(anyhow!(
        "Feerates perkb object did not contain \
        blockcount:{blockcount} feerate"
    ))
}

#[cfg(test)]
mod tests {
    use cln_rpc::model::responses::FeeratesPerkbEstimates;
    use serde_json::json;

    use super::*;

    fn sample_feerates() -> FeeratesPerkb {
        FeeratesPerkb {
            mutual_close: None,
            opening: None,
            penalty: None,
            splice: None,
            unilateral_anchor_close: None,
            unilateral_close: None,
            estimates: vec![FeeratesPerkbEstimates {
                blockcount: 6,
                feerate: 10_000,
                smoothed_feerate: 10_000,
            }],
            floor: 1_000,
            min_acceptable: 7_500,
            max_acceptable: 50_000,
        }
    }

    #[test]
    fn consolidate_rejects_min_utxos_below_two() {
        let fr = sample_feerates();
        assert!(parse_consolidate_args(&json!({"feerate": 10_000, "min_utxos": 0}), &fr).is_err());
        assert!(parse_consolidate_args(&json!({"feerate": 10_000, "min_utxos": 1}), &fr).is_err());
        assert_eq!(
            parse_consolidate_args(&json!({"feerate": 10_000, "min_utxos": 2}), &fr).unwrap(),
            (10_000, 2)
        );
        assert_eq!(
            parse_consolidate_args(&json!({"feerate": 10_000, "min_utxos": 1_000}), &fr).unwrap(),
            (10_000, 1_000)
        );
    }

    #[test]
    fn consolidate_rejects_unknown_object_keys() {
        let fr = sample_feerates();
        assert!(parse_consolidate_args(&json!({"fee_rate": 10_000}), &fr).is_err());
        assert!(parse_consolidate_args(&json!({"feerate": 10_000, "min_utxo": 5}), &fr).is_err());
        assert!(parse_consolidate_below_args(&json!({"fee_rate": 10_000})).is_err());
    }

    #[test]
    fn consolidate_defaults_feerate_and_checks_bounds() {
        let fr = sample_feerates();
        assert_eq!(
            parse_consolidate_args(&json!({}), &fr).unwrap(),
            (10_000, 10)
        );
        assert_eq!(
            parse_consolidate_args(&json!([]), &fr).unwrap(),
            (10_000, 10)
        );
        assert!(parse_consolidate_args(&json!({"feerate": 7_499}), &fr).is_err());
        assert!(parse_consolidate_args(&json!({"feerate": 50_001}), &fr).is_err());
    }

    #[test]
    fn consolidate_below_requires_nonzero_feerate_and_allows_high_threshold() {
        assert!(parse_consolidate_below_args(&json!({})).is_err());
        assert!(parse_consolidate_below_args(&json!([])).is_err());
        assert!(parse_consolidate_below_args(&json!({"min_utxos": 5})).is_err());
        assert!(parse_consolidate_below_args(&json!({"feerate": 0, "min_utxos": 5})).is_err());
        assert_eq!(
            parse_consolidate_below_args(&json!({"feerate": 10_000_000, "min_utxos": 5})).unwrap(),
            (10_000_000, 5)
        );
    }
}
