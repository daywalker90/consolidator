use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use anyhow::anyhow;
use cln_plugin::{
    Builder,
    RpcMethodBuilder,
    options::{
        ConfigOption,
        DefaultBooleanConfigOption,
        DefaultIntegerConfigOption,
        DefaultStringConfigOption,
    },
};
use cln_rpc::ClnRpc;
use consolidate::{
    consolidate,
    consolidate_below,
    consolidate_cancel,
    del_consolidate,
    load_consolidate,
};
use parse::check_options;
use tokio::sync::watch::{Receiver, Sender, channel};

mod consolidate;
mod parse;

const OPT_CONSOLIDATE_INTERVAL: DefaultIntegerConfigOption = ConfigOption::new_i64_with_default(
    "consolidator-interval",
    3600,
    "Set the interval in seconds between feerate checks for `consolidate-below` (minimum: 1, default: 3600).",
);
const OPT_CONSOLIDATE_FEE_MULTI: DefaultStringConfigOption = ConfigOption::new_str_with_default(
    "consolidator-feemulti",
    "1.1",
    "Set the feerate multiplier for the `consolidate-below` broadcast transaction (range: 0.3 to 3.0, default: 1.1). \
    The plugin does not apply this multiplier to the feerate check.",
);
const OPT_CONSOLIDATE_PERSIST: DefaultBooleanConfigOption = ConfigOption::new_bool_with_default(
    "consolidator-persist",
    false,
    "Keep an active `consolidate-below` task across plugin and node restarts.",
);
const OPT_FEE_BLOCKCOUNT: u32 = 6;

fn main() -> Result<(), anyhow::Error> {
    if std::env::var_os("CLN_PLUGIN_LOG").is_none() {
        // SAFETY: Called before starting the tokio runtime while still single-threaded.
        unsafe { std::env::set_var("CLN_PLUGIN_LOG", "cln_plugin=info,cln_rpc=info,debug") };
    }
    log_panics::init();

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async_main())
}

async fn async_main() -> Result<(), anyhow::Error> {
    let confplugin = match Builder::new(tokio::io::stdin(), tokio::io::stdout())
        .rpcmethod_from_builder(
            RpcMethodBuilder::new("consolidate", consolidate)
                .description(
                    "Consolidate UTXOs now at `feerate` in `perkb` (default: `blockcount:6`).",
                )
                .usage("[feerate] [min_utxos]"),
        )
        .rpcmethod_from_builder(
            RpcMethodBuilder::new("consolidate-below", consolidate_below)
                .description(
                    "Wait for `blockcount:6` to drop below `feerate` in `perkb`, then consolidate UTXOs once.",
                )
                .usage("feerate [min_utxos]"),
        )
        .rpcmethod(
            "consolidate-cancel",
            "Cancel the active `consolidate-below` task.",
            consolidate_cancel,
        )
        .option(OPT_CONSOLIDATE_INTERVAL)
        .option(OPT_CONSOLIDATE_FEE_MULTI)
        .option(OPT_CONSOLIDATE_PERSIST)
        .dynamic()
        .configure()
        .await?
    {
        Some(plugin) => {
            if let Err(e) = check_options(&plugin) {
                plugin.disable(&e.to_string()).await?;
                return Ok(());
            }
            plugin
        }
        None => return Err(anyhow!("Error configuring the plugin!")),
    };
    let (consolidate_cancel_tx, consolidate_cancel_rx) = channel(false);
    let (below_running_tx, below_running_rx) = channel(false);
    let state = PluginState {
        consolidate_lock: Arc::new(Mutex::new(None)),
        consolidate_cancel: Arc::new(consolidate_cancel_tx),
        _consolidate_cancel_rx: Arc::new(consolidate_cancel_rx),
        below_running: Arc::new(below_running_tx),
        _below_running_rx: Arc::new(below_running_rx),
    };
    match confplugin.start(state).await {
        Ok(plugin) => {
            let mut rpc = ClnRpc::new(
                Path::new(&plugin.configuration().lightning_dir)
                    .join(&plugin.configuration().rpc_file),
            )
            .await?;
            if plugin.option(&OPT_CONSOLIDATE_PERSIST).unwrap() {
                match load_consolidate(&mut rpc).await {
                    Ok(args) => match consolidate_below(plugin.clone(), args.clone()).await {
                        Ok(_co) => log::info!(
                            "Successfully started saved consolidate-below command with: {args}."
                        ),
                        Err(ce) => {
                            log::info!("Error starting saved consolidate-below command: {ce}");
                        }
                    },
                    Err(e) => log::info!("Loading persisted consolidate command: {e}"),
                }
            } else if let Err(e) = del_consolidate(&mut rpc).await {
                log::debug!("Clearing persisted consolidate command: {e}");
            }

            plugin.join().await
        }
        _ => Err(anyhow!("Error starting the plugin!")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveJob {
    Consolidate,
    ConsolidateBelow,
}

#[derive(Debug, Clone)]
pub struct PluginState {
    consolidate_lock: Arc<Mutex<Option<ActiveJob>>>,
    consolidate_cancel: Arc<Sender<bool>>,
    // Keeps a receiver alive so that `consolidate_cancel` never sends into
    // a channel with no receivers when no task is running.
    _consolidate_cancel_rx: Arc<Receiver<bool>>,
    below_running: Arc<Sender<bool>>,
    _below_running_rx: Arc<Receiver<bool>>,
}
