import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import static_routes as routes


class DesktopRoutes(unittest.TestCase):
    def setUp(self):
        sandbox = tempfile.TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        directory = Path(sandbox.name)
        self.child = Mock()
        self.child.poll.return_value = None
        self.bridge = Mock()
        self.start = Mock(return_value=self.child)
        self.measure = Mock(return_value={"codex": ["1.1.1.1"] * 2})
        mocks = patch.multiple(
            routes,
            ROOT=directory,
            VAULT=directory / "vault",
            start=self.start,
            available=Mock(return_value=True),
            owner=Mock(return_value=self.bridge),
            measure=self.measure,
        )
        mocks.start()
        self.addCleanup(mocks.stop)
        routes.save(
            {"codex": "8.8.8.8:443:dummy:old", "antigravity": "8.8.4.4:443:dummy:old"}
        )
        self.request = {
            "action": "save",
            "key": "codex",
            "host": "1.1.1.1",
            "port": 443,
            "username": "dummy",
            "password": "sample-only",
            "revision": routes.revision(),
        }

    def test_redaction_and_update(self):
        state = routes.manage(self.request)
        self.assertNotIn("dummy", json.dumps(state))
        self.assertNotIn("sample-only", json.dumps(state))
        self.assertNotIn(b"sample-only", routes.VAULT.read_bytes())
        self.assertTrue(routes.load()["codex"].startswith("1.1.1.1:443:"))
        self.assertTrue(routes.load()["antigravity"].startswith("8.8.4.4:443:"))
        self.assertEqual(len(state["items"]), 2)

    def test_rollback(self):
        self.measure.return_value = {"codex": [None, "1.1.1.1"]}
        with self.assertRaises(routes.RouteError):
            routes.manage(self.request)
        self.assertEqual(self.request["revision"], routes.revision())
        self.child.terminate.assert_called_once()
        self.assertEqual(self.start.call_count, 2)
        self.assertEqual(self.start.call_args.args[0], routes.load())

    def test_conflict(self):
        with self.assertRaises(routes.RouteError):
            routes.manage({**self.request, "revision": "old"})
        self.bridge.terminate.assert_not_called()
        self.start.assert_not_called()

    def test_add_and_isolation(self):
        self.measure.return_value = {"extra-18084": ["1.1.1.1"] * 2}
        state = routes.manage({**self.request, "key": ""})
        self.assertEqual([i["local"] for i in state["items"]], [18082, 18083, 18084])
        cfg = json.loads(routes.config(routes.load()))
        self.assertEqual(cfg["rules"], ["MATCH,REJECT"])
        self.assertTrue(all(p["dialer-proxy"] == "front" for p in cfg["proxies"][1:]))

    def test_auto_start_missing_bridge(self):
        routes.owner.return_value = None
        self.assertTrue(routes.manage({"action": "ensure"})["running"])
        self.start.assert_called_once()

    def test_no_clash(self):
        routes.available.return_value = False
        self.assertFalse(routes.manage({"action": "verify"})["running"])
        with self.assertRaises(routes.RouteError):
            routes.manage(self.request)
        self.start.assert_not_called()
        self.measure.assert_not_called()


if __name__ == "__main__":
    unittest.main()
