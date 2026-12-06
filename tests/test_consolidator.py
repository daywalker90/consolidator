#!/usr/bin/python


import pytest
from pyln.client import RpcError
from pyln.testing.fixtures import *  # noqa: F403
from pyln.testing.utils import sync_blockheight, wait_for
from util import get_plugin  # noqa: F401


def test_basic(node_factory, bitcoind, get_plugin):  # noqa: F811
    l1 = node_factory.get_node(
        options={
            "plugin": get_plugin,
            "log-level": "debug",
        }
    )
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)
    l1.fundwallet(20_000)
    l1.fundwallet(50_000)
    l1.fundwallet(590)
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)

    with pytest.raises(
        RpcError, match=r"Feerate 2000perkb is below min_acceptable of 7500perkb"
    ):
        l1.rpc.call("consolidate", {"feerate": 2000, "min_utxos": 5})

    with pytest.raises(
        RpcError, match=r"Not enough UTXO's to consolidate: Current:5 Wanted:>=10"
    ):
        l1.rpc.call("consolidate", {"feerate": 8500, "min_utxos": 10})

    result = l1.rpc.call("consolidate", {"feerate": 8500, "min_utxos": 5})

    assert result["num_utxos_consolidating"] == 5

    tx = bitcoind.rpc.decoderawtransaction(result["tx"])
    assert float(tx["vout"][0]["value"]) * 100000000 > (420000 - tx["vsize"] * 2) * 0.99
    assert float(tx["vout"][0]["value"]) * 100000000 < (420000 - tx["vsize"] * 2) * 1.01
    # assert float(tx["vout"][0]["value"]) * 100000000 == 420000 - 2193

    bitcoind.generate_block(1, wait_for_mempool=1)
    sync_blockheight(bitcoind, [l1])

    result = l1.rpc.call("consolidate", {"feerate": 7500, "min_utxos": 2})

    assert result["num_utxos_consolidating"] == 2

    tx = bitcoind.rpc.decoderawtransaction(result["tx"])
    assert float(tx["vout"][0]["value"]) * 100000000 > (420000 - tx["vsize"] * 2) * 0.99
    assert float(tx["vout"][0]["value"]) * 100000000 < (420000 - tx["vsize"] * 2) * 1.01


def test_below(node_factory, get_plugin):  # noqa: F811
    l1 = node_factory.get_node(
        options={"plugin": get_plugin, "log-level": "debug", "consolidator-interval": 2}
    )
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)
    l1.fundwallet(20_000)
    l1.fundwallet(50_000)
    l1.fundwallet(590)
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)

    result = l1.rpc.call("consolidate-below", {"feerate": 8000, "min_utxos": 5})

    assert result["result"] == "OK"

    wait_for(
        lambda: l1.daemon.is_in_log(
            r"Feerate not low enough yet: Current:44000perkb Wanted:<8000perkb"
        )
    )

    with pytest.raises(RpcError, match=r"Already have a consolidate-below running!"):
        l1.rpc.call("consolidate-below", {"feerate": 31000, "min_utxos": 5})

    result = l1.rpc.call("consolidate-cancel", {})
    assert result["result"] == "Canceled"
    wait_for(lambda: l1.daemon.is_in_log(r"consolidate_below CANCELED"))

    result = l1.rpc.call("consolidate-below", {"feerate": 44001, "min_utxos": 5})
    assert result["result"] == "OK"
    wait_for(lambda: l1.daemon.is_in_log(r"consolidate_below: SUCCESS:"))


def test_persist(node_factory, bitcoind, get_plugin):  # noqa: F811
    l1 = node_factory.get_node(
        options={
            "log-level": "debug",
        }
    )
    plugin_opts = {
        "consolidator-interval": 2,
        "consolidator-persist": True,
    }
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)
    l1.fundwallet(20_000)
    l1.fundwallet(50_000)
    l1.fundwallet(590)
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)

    l1.rpc.call(
        "plugin", {**{"subcommand": "start", "plugin": str(get_plugin)}, **plugin_opts}
    )

    result = l1.rpc.call("consolidate-below", {"feerate": 8000, "min_utxos": 5})
    assert result["result"] == "OK"
    wait_for(
        lambda: l1.daemon.is_in_log(
            r"Feerate not low enough yet: Current:44000perkb Wanted:<8000perkb"
        )
    )

    storage = l1.rpc.call(
        "listdatastore", {"key": ["consolidator", "consolidate-below"]}
    )["datastore"]
    assert storage[0]["string"] == '{"feerate":8000,"min_utxos":5}'

    with pytest.raises(RpcError, match=r"Already have a consolidate-below running!"):
        l1.rpc.call("consolidate-below", {"feerate": 31000, "min_utxos": 5})

    result = l1.rpc.call("consolidate-cancel", {})
    assert result["result"] == "Canceled"
    wait_for(lambda: l1.daemon.is_in_log(r"consolidate_below CANCELED"))

    storage = l1.rpc.call(
        "listdatastore", {"key": ["consolidator", "consolidate-below"]}
    )["datastore"]
    assert len(storage) == 0

    result = l1.rpc.call("consolidate-below", {"feerate": 8000, "min_utxos": 5})
    assert result["result"] == "OK"
    wait_for(
        lambda: l1.daemon.is_in_log(
            r"Feerate not low enough yet: Current:44000perkb Wanted:<8000perkb"
        )
    )

    l1.rpc.call("plugin", {"subcommand": "stop", "plugin": "consolidator"})
    l1.rpc.call(
        "plugin", {**{"subcommand": "start", "plugin": str(get_plugin)}, **plugin_opts}
    )
    wait_for(
        lambda: l1.daemon.is_in_log(
            (
                r"Successfully started saved consolidate-below command with: "
                r'{.*"feerate.*":8000,.*"min_utxos.*":5}'
            )
        )
    )

    result = l1.rpc.call("consolidate-cancel", {})
    assert result["result"] == "Canceled"
    wait_for(lambda: l1.daemon.is_in_log(r"consolidate_below CANCELED"))

    l1.rpc.call("plugin", {"subcommand": "stop", "plugin": "consolidator"})
    l1.rpc.call(
        "plugin", {**{"subcommand": "start", "plugin": str(get_plugin)}, **plugin_opts}
    )
    wait_for(
        lambda: l1.daemon.is_in_log(
            r"Loading persisted consolidate command: No consolidate job found"
        )
    )

    l1.rpc.call("plugin", {"subcommand": "stop", "plugin": "consolidator"})
    plugin_opts = {
        "consolidator-interval": 2,
        "consolidator-persist": False,
    }
    l1.rpc.call(
        "plugin", {**{"subcommand": "start", "plugin": str(get_plugin)}, **plugin_opts}
    )

    result = l1.rpc.call("consolidate-below", {"feerate": 8000, "min_utxos": 5})
    assert result["result"] == "OK"
    wait_for(
        lambda: l1.daemon.is_in_log(
            r"Feerate not low enough yet: Current:44000perkb Wanted:<8000perkb"
        )
    )

    l1.rpc.call("plugin", {"subcommand": "stop", "plugin": "consolidator"})
    l1.rpc.call(
        "plugin", {**{"subcommand": "start", "plugin": str(get_plugin)}, **plugin_opts}
    )

    result = l1.rpc.call("consolidate-below", {"feerate": 8000, "min_utxos": 5})
    assert result["result"] == "OK"
    wait_for(
        lambda: l1.daemon.is_in_log(
            r"Feerate not low enough yet: Current:44000perkb Wanted:<8000perkb"
        )
    )


def test_cancel_without_task(node_factory, get_plugin):  # noqa: F811
    """consolidate-cancel must be an idempotent no-op, even with no task running."""
    l1 = node_factory.get_node(
        options={"plugin": get_plugin, "log-level": "debug", "consolidator-interval": 2}
    )
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)
    l1.fundwallet(20_000)
    l1.fundwallet(50_000)
    l1.fundwallet(590)
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)

    # No task was ever started: this used to return a transport error.
    result = l1.rpc.call("consolidate-cancel", {})
    assert result["result"] == "Canceled"

    # After a task ran and was canceled, canceling again is also a no-op.
    l1.rpc.call("consolidate-below", {"feerate": 8000, "min_utxos": 5})
    wait_for(
        lambda: l1.daemon.is_in_log(
            r"Feerate not low enough yet: Current:44000perkb Wanted:<8000perkb"
        )
    )
    result = l1.rpc.call("consolidate-cancel", {})
    assert result["result"] == "Canceled"
    wait_for(lambda: l1.daemon.is_in_log(r"consolidate_below CANCELED"))
    result = l1.rpc.call("consolidate-cancel", {})
    assert result["result"] == "Canceled"


def test_consolidate_blocks_during_below(node_factory, get_plugin):  # noqa: F811
    """A direct consolidate must be refused while consolidate-below runs."""
    l1 = node_factory.get_node(
        options={"plugin": get_plugin, "log-level": "debug", "consolidator-interval": 2}
    )
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)
    l1.fundwallet(20_000)
    l1.fundwallet(50_000)
    l1.fundwallet(590)
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)

    l1.rpc.call("consolidate-below", {"feerate": 8000, "min_utxos": 5})
    wait_for(
        lambda: l1.daemon.is_in_log(
            r"Feerate not low enough yet: Current:44000perkb Wanted:<8000perkb"
        )
    )

    # consolidate-below holds the lock, so a direct consolidate must refuse.
    with pytest.raises(RpcError, match=r"Already have a consolidate-below running!"):
        l1.rpc.call("consolidate", {"feerate": 8500, "min_utxos": 5})

    # After cancel, the lock is released and a direct consolidate works again.
    result = l1.rpc.call("consolidate-cancel", {})
    assert result["result"] == "Canceled"
    result = l1.rpc.call("consolidate", {"feerate": 8500, "min_utxos": 5})
    assert result["num_utxos_consolidating"] == 5


def test_arg_validation(node_factory, get_plugin):  # noqa: F811
    """Invalid arguments are rejected upfront without locking or persisting."""
    l1 = node_factory.get_node(
        options={
            "plugin": get_plugin,
            "log-level": "debug",
            "consolidator-interval": 2,
            "consolidator-persist": True,
        }
    )
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)

    # min_utxos < 2 must be rejected.
    with pytest.raises(RpcError, match=r"min_utxos must be at least 2"):
        l1.rpc.call("consolidate", {"feerate": 8500, "min_utxos": 0})
    with pytest.raises(RpcError, match=r"min_utxos must be at least 2"):
        l1.rpc.call("consolidate", {"feerate": 8500, "min_utxos": 1})

    # Unknown object keys must be rejected instead of falling back to defaults.
    with pytest.raises(RpcError, match=r"Unknown argument: fee_rate"):
        l1.rpc.call("consolidate", {"fee_rate": 8500, "min_utxos": 2})
    with pytest.raises(RpcError, match=r"Unknown argument: min_utxo"):
        l1.rpc.call("consolidate", {"feerate": 8500, "min_utxo": 2})

    # consolidate-below must reject missing/zero/invalid args upfront.
    with pytest.raises(RpcError, match=r"Missing required feerate argument"):
        l1.rpc.call("consolidate-below", {})
    with pytest.raises(RpcError, match=r"Feerate must be greater than 0"):
        l1.rpc.call("consolidate-below", {"feerate": 0, "min_utxos": 2})
    with pytest.raises(RpcError, match=r"min_utxos must be at least 2"):
        l1.rpc.call("consolidate-below", {"feerate": 8000, "min_utxos": 0})
    with pytest.raises(RpcError, match=r"Unknown argument: fee_rate"):
        l1.rpc.call("consolidate-below", {"fee_rate": 8000, "min_utxos": 2})

    # None of the rejected consolidate-below calls should have persisted or locked.
    storage = l1.rpc.call(
        "listdatastore", {"key": ["consolidator", "consolidate-below"]}
    )["datastore"]
    assert len(storage) == 0

    # Omitting feerate on direct consolidate defaults to blockcount:6 and succeeds.
    result = l1.rpc.call("consolidate", {"min_utxos": 3})
    assert result["num_utxos_consolidating"] == 3


def test_below_high_threshold_and_sync_cancel(node_factory, get_plugin):  # noqa: F811
    """consolidate-below accepts thresholds above max_acceptable and cancels synchronously."""
    l1 = node_factory.get_node(
        options={
            "plugin": get_plugin,
            "log-level": "debug",
            "consolidator-interval": 60,
            "consolidator-persist": True,
        }
    )
    for _ in range(5):
        l1.fundwallet(100_000)

    # Cancel must complete synchronously even with a long interval (60s),
    # immediately releasing the lock and deleting the persisted datastore entry.
    assert l1.rpc.call("consolidate-below", {"feerate": 8000, "min_utxos": 3}) == {
        "result": "OK"
    }
    wait_for(
        lambda: l1.daemon.is_in_log(
            r"Feerate not low enough yet: Current:44000perkb Wanted:<8000perkb"
        )
    )
    assert l1.rpc.call("consolidate-cancel", {}) == {"result": "Canceled"}
    storage = l1.rpc.call(
        "listdatastore", {"key": ["consolidator", "consolidate-below"]}
    )["datastore"]
    assert len(storage) == 0

    # Immediately starting a new consolidate-below with a threshold well above
    # CLN's max_acceptable must succeed without waiting.
    max_acceptable = l1.rpc.feerates("perkb")["perkb"]["max_acceptable"]
    assert l1.rpc.call(
        "consolidate-below", {"feerate": max_acceptable * 10, "min_utxos": 3}
    ) == {"result": "OK"}
    wait_for(lambda: l1.daemon.is_in_log(r"consolidate_below: SUCCESS:"))


def test_option_validation(node_factory, get_plugin):  # noqa: F811
    """Invalid option values disable the plugin with accurate range messages."""
    l1 = node_factory.get_node(options={"log-level": "debug"})

    with pytest.raises(
        RpcError,
        match=r"consolidator-interval outside of valid range \[1,9223372036854775807\]",
    ):
        l1.rpc.call(
            "plugin",
            {
                "subcommand": "start",
                "plugin": str(get_plugin),
                "consolidator-interval": 0,
            },
        )

    with pytest.raises(
        RpcError, match=r"consolidator-feemulti outside of allowed range \[0\.3,3\.0\]"
    ):
        l1.rpc.call(
            "plugin",
            {
                "subcommand": "start",
                "plugin": str(get_plugin),
                "consolidator-feemulti": "0.2",
            },
        )


def test_persist_false_clears_stale_datastore_entry(node_factory, get_plugin):  # noqa: F811
    """Restarting with consolidator-persist=false clears any stale persisted entry."""
    l1 = node_factory.get_node(options={"log-level": "debug"})
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)
    l1.fundwallet(100_000)

    l1.rpc.call(
        "plugin",
        {
            "subcommand": "start",
            "plugin": str(get_plugin),
            "consolidator-interval": 2,
            "consolidator-persist": True,
        },
    )
    l1.rpc.call("consolidate-below", {"feerate": 8000, "min_utxos": 2})
    wait_for(lambda: l1.daemon.is_in_log(r"Feerate not low enough yet"))

    # Restart with persist disabled: the stale datastore entry must be cleared on startup.
    l1.rpc.call("plugin", {"subcommand": "stop", "plugin": "consolidator"})
    l1.rpc.call(
        "plugin",
        {
            "subcommand": "start",
            "plugin": str(get_plugin),
            "consolidator-interval": 2,
            "consolidator-persist": False,
        },
    )
    wait_for(
        lambda: len(
            l1.rpc.call("listdatastore", {"key": ["consolidator", "consolidate-below"]})[
                "datastore"
            ]
        )
        == 0
    )

    # Re-enabling persist later must not resurrect the old job from run 1.
    l1.rpc.call("plugin", {"subcommand": "stop", "plugin": "consolidator"})
    l1.rpc.call(
        "plugin",
        {
            "subcommand": "start",
            "plugin": str(get_plugin),
            "consolidator-interval": 2,
            "consolidator-persist": True,
        },
    )
    wait_for(
        lambda: l1.daemon.is_in_log(
            r"Loading persisted consolidate command: No consolidate job found"
        )
    )
