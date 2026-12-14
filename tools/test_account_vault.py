import base64
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import account_vault as vault


def make_jwt(email: str) -> str:
    header = base64.urlsafe_b64encode(b'{"alg":"none"}').decode().rstrip("=")
    body = base64.urlsafe_b64encode(json.dumps({"email": email}).encode()).decode().rstrip("=")
    return f"{header}.{body}.sig"


def codex_cred(email: str, token: str = "tok-codex-secret") -> str:
    return json.dumps(
        {
            "OPENAI_API_KEY": None,
            "tokens": {
                "id_token": make_jwt(email),
                "access_token": token,
                "refresh_token": "ref-" + token,
                "account_id": "acct_" + email.split("@")[0],
            },
            "last_refresh": "2026-12-14T00:00:00Z",
        }
    )


def agy_cred(email: str, token: str = "tok-agy-secret") -> str:
    return json.dumps(
        {
            "token": {
                "access_token": token,
                "token_type": "Bearer",
                "refresh_token": "ref-" + token,
                "expiry": "2026-12-14T15:00:00Z",
                "expires_in": 3599,
            },
            "auth_method": "oauth-personal",
            "id_token_email": email,
        }
    )


class AccountVaultTests(unittest.TestCase):
    def setUp(self):
        sandbox = tempfile.TemporaryDirectory()
        self.addCleanup(sandbox.cleanup)
        self.root = Path(sandbox.name)
        self.vault_root = self.root / "accounts"
        self.route_root = self.root / "routes"
        self.user_home = self.root / "user"
        self.keyring: dict[str, str] = {}

        def fake_read_kr():
            return self.keyring.get(vault.AGY_CRED_TARGET)

        def fake_write_kr(raw: str):
            self.keyring[vault.AGY_CRED_TARGET] = raw

        mocks = patch.multiple(
            vault,
            VAULT_ROOT=self.vault_root,
            VAULT_FILE=self.vault_root / "vault.dpapi",
            BACKUP_DIR=self.vault_root / "cli-backups",
            ROUTE_ROOT=self.route_root,
            ROUTE_VAULT=self.route_root / "upstreams.dpapi",
            USER_HOME=self.user_home,
            _read_agy_keyring=fake_read_kr,
            _write_agy_keyring=fake_write_kr,
            _stop_owned_bridge_if_running=lambda: None,
        )
        mocks.start()
        self.addCleanup(mocks.stop)

    def _seed_routes(self, routes_map: dict):
        self.route_root.mkdir(parents=True, exist_ok=True)
        blob = vault._dpapi_protect(json.dumps(routes_map).encode("utf-8"), "T3 routes")
        (self.route_root / "upstreams.dpapi").write_bytes(blob)

    def test_upsert_redaction_and_conflict(self):
        state = vault.manage(
            {
                "action": "upsert",
                "driver": "codex",
                "name": "Work Codex",
                "routeKey": "codex",
                "credential": codex_cred("alice@example.com", "super-secret-token"),
            }
        )
        self.assertEqual(len(state["accounts"]), 1)
        acc = state["accounts"][0]
        self.assertNotIn("super-secret-token", json.dumps(state))
        self.assertNotIn(b"super-secret-token", vault.VAULT_FILE.read_bytes())
        self.assertIn("al***@ex***.com", acc["hint"])

        with self.assertRaises(vault.VaultError):
            vault.manage(
                {
                    "action": "delete",
                    "id": acc["id"],
                    "expectedRevision": "stale-revision",
                }
            )

        after = vault.manage(
            {
                "action": "delete",
                "id": acc["id"],
                "expectedRevision": state["revision"],
            }
        )
        self.assertEqual(after["accounts"], [])

    def test_invalid_credentials_rejected(self):
        for bad in ("", "not-json", "[]", "{}", '{"tokens":{}}'):
            with self.assertRaises(vault.VaultError):
                vault.parse_credential("codex", bad)
        with self.assertRaises(vault.VaultError):
            vault.parse_credential("antigravity", '{"id_token_email":"a@b.com"}')

    def test_switch_local_cli_codex_and_agy_with_backup_and_keyring(self):
        # Seed existing local Codex auth + custom config.toml
        codex_dir = self.user_home / ".codex"
        codex_dir.mkdir(parents=True)
        (codex_dir / "auth.json").write_text(codex_cred("old@example.com", "old-codex"), encoding="utf-8")
        (codex_dir / "config.toml").write_text("requires_openai_auth = false\n", encoding="utf-8")

        # Seed existing local AGY auth in keyring + file
        agy_dir = self.user_home / ".gemini" / "antigravity-cli"
        agy_dir.mkdir(parents=True)
        old_agy = agy_cred("old-agy@example.com", "old-agy-tok")
        (agy_dir / "antigravity-oauth-token").write_text(old_agy, encoding="utf-8")
        self.keyring[vault.AGY_CRED_TARGET] = old_agy

        # Add new Codex and AGY accounts into vault
        c_state = vault.manage(
            {
                "action": "upsert",
                "driver": "codex",
                "name": "New Codex",
                "credential": codex_cred("new@example.com", "new-codex-tok"),
            }
        )
        a_state = vault.manage(
            {
                "action": "upsert",
                "driver": "antigravity",
                "name": "New AGY",
                "credential": agy_cred("new-agy@example.com", "new-agy-tok"),
            }
        )

        # Switch Codex CLI
        sw_c = vault.manage({"action": "switch_cli", "id": c_state["accountId"]})
        self.assertTrue(sw_c["backupSaved"])
        self.assertIn("requires_openai_auth", sw_c["notice"])
        self.assertEqual(sw_c["localCli"]["codex"]["matchedAccountId"], c_state["accountId"])
        self.assertIn("new-codex-tok", (codex_dir / "auth.json").read_text(encoding="utf-8"))
        # Original config.toml untouched
        self.assertIn("requires_openai_auth = false", (codex_dir / "config.toml").read_text(encoding="utf-8"))

        # Switch AGY CLI (both file and Windows keyring updated!)
        sw_a = vault.manage({"action": "switch_cli", "id": a_state["accountId"]})
        self.assertTrue(sw_a["backupSaved"])
        self.assertTrue(sw_a["localCli"]["antigravity"]["keyringSynced"])
        self.assertEqual(sw_a["localCli"]["antigravity"]["matchedAccountId"], a_state["accountId"])
        self.assertIn("new-agy-tok", (agy_dir / "antigravity-oauth-token").read_text(encoding="utf-8"))
        self.assertIn("new-agy-tok", self.keyring[vault.AGY_CRED_TARGET])

        # Verify backups are DPAPI encrypted (no plaintext tokens)
        backups = list(vault.BACKUP_DIR.glob("*.dpapi"))
        self.assertEqual(len(backups), 2)
        for b in backups:
            raw = b.read_bytes()
            self.assertNotIn(b"old-codex", raw)
            self.assertNotIn(b"old-agy-tok", raw)

    def test_import_agy_refresh_token_array_converts_to_consumer_format(self):
        raw_list = json.dumps(
            [
                {"email": "new1@gmail.com", "refresh_token": "1//0refresh-token-1"},
                {"email": "new2@gmail.com", "refresh_token": "1//0refresh-token-2"},
            ]
        )
        res = vault.manage(
            {
                "action": "import_credential_text",
                "driver": "antigravity",
                "name": "",
                "routeKey": "antigravity",
                "content": raw_list,
            }
        )
        self.assertEqual(len(res["importedIds"]), 2)
        self.assertEqual(len(res["accounts"]), 2)
        self.assertNotIn("1//0refresh-token-1", json.dumps(res))
        cred = vault.manage({"action": "get_credential", "id": res["importedIds"][0]})
        parsed = json.loads(cred["credential"])
        self.assertEqual(parsed["auth_method"], "consumer")
        self.assertEqual(parsed["id_token_email"], "new1@gmail.com")
        self.assertEqual(parsed["token"]["refresh_token"], "1//0refresh-token-1")

    def test_capture_local_cli(self):
        agy_dir = self.user_home / ".gemini" / "antigravity-cli"
        agy_dir.mkdir(parents=True)
        self.keyring[vault.AGY_CRED_TARGET] = agy_cred("local@example.com", "local-tok")
        res = vault.manage({"action": "capture_local", "driver": "antigravity"})
        self.assertEqual(len(res["accounts"]), 1)
        self.assertTrue(res["accounts"][0]["localActive"])

    def test_export_and_import_bundle_with_and_without_routes_and_remapping(self):
        self._seed_routes(
            {
                "antigravity": "203.0.113.10:443:user1:pass1",
                "codex": "198.51.100.20:443:user2:pass2",
            }
        )
        s1 = vault.manage(
            {
                "action": "upsert",
                "id": "codex_work",
                "driver": "codex",
                "name": "Codex Work",
                "routeKey": "codex",
                "credential": codex_cred("work@example.com", "work-secret"),
            }
        )
        s2 = vault.manage(
            {
                "action": "upsert",
                "id": "agy_main",
                "driver": "antigravity",
                "name": "AGY Main",
                "routeKey": "antigravity",
                "credential": agy_cred("agy@example.com", "agy-secret"),
            }
        )

        # 1. Export WITHOUT routes
        pack_no_routes = self.root / "no-routes.t3pack"
        exp1 = vault.manage(
            {
                "action": "export_bundle",
                "accountIds": ["codex_work"],
                "includeRoutes": False,
                "passphrase": "strong-pass-123",
                "outputPath": str(pack_no_routes),
            }
        )
        self.assertEqual(exp1["accountCount"], 1)
        self.assertEqual(exp1["routeCount"], 0)
        raw_pack1 = pack_no_routes.read_bytes()
        self.assertNotIn(b"work-secret", raw_pack1)
        self.assertNotIn(b"pass2", raw_pack1)

        # Wrong passphrase must fail
        with self.assertRaises(vault.VaultError):
            vault.manage(
                {
                    "action": "inspect_bundle",
                    "inputPath": str(pack_no_routes),
                    "passphrase": "wrong-pass",
                }
            )

        # 2. Export WITH linked routes
        pack_full = self.root / "full.t3pack"
        exp2 = vault.manage(
            {
                "action": "export_bundle",
                "accountIds": ["codex_work", "agy_main"],
                "includeRoutes": True,
                "routeScope": "linked",
                "passphrase": "strong-pass-456",
                "outputPath": str(pack_full),
            }
        )
        self.assertEqual(exp2["accountCount"], 2)
        self.assertEqual(exp2["routeCount"], 2)
        self.assertNotIn(b"pass2", pack_full.read_bytes())

        # 3. Simulate a DIFFERENT computer where "codex" port 18083 is already taken by another IP
        # and "antigravity" already has the same upstream IP:port (dedup test)
        vault.VAULT_FILE.unlink()
        self._seed_routes(
            {
                "antigravity": "203.0.113.10:443:user1:pass1",
                "codex": "198.51.100.99:443:other:otherpass",
            }
        )
        preview = vault.manage(
            {
                "action": "inspect_bundle",
                "inputPath": str(pack_full),
                "passphrase": "strong-pass-456",
            }
        )
        self.assertEqual(len(preview["accounts"]), 2)
        self.assertNotIn("work-secret", json.dumps(preview))
        self.assertNotIn("pass2", json.dumps(preview))
        route_plans = {r["key"]: r for r in preview["routes"]}
        self.assertEqual(route_plans["antigravity"]["conflict"], "same_upstream")
        self.assertEqual(route_plans["codex"]["conflict"], "port_taken")
        self.assertEqual(route_plans["codex"]["mappedKey"], "extra-18084")

        imported = vault.manage(
            {
                "action": "import_bundle",
                "inputPath": str(pack_full),
                "passphrase": "strong-pass-456",
                "importRoutes": True,
                "conflictMode": "skip",
            }
        )
        self.assertEqual(set(imported["importedAccounts"]), {"codex_work", "agy_main"})
        self.assertEqual(imported["importedRoutes"], 1)  # antigravity deduped, codex added as extra-18084
        # Account codex_work automatically remapped to extra-18084!
        by_id = {a["id"]: a for a in imported["vault"]["accounts"]}
        self.assertEqual(by_id["codex_work"]["routeKey"], "extra-18084")
        self.assertEqual(by_id["agy_main"]["routeKey"], "antigravity")
        # Merged routes encrypted in DPAPI contain all 3 routes
        merged_routes = vault._load_routes_dict()
        self.assertEqual(set(merged_routes.keys()), {"antigravity", "codex", "extra-18084"})
        self.assertTrue(merged_routes["extra-18084"].startswith("198.51.100.20:443:"))

        # 4. Re-import with conflictMode=skip vs copy
        re_skip = vault.manage(
            {
                "action": "import_bundle",
                "inputPath": str(pack_full),
                "passphrase": "strong-pass-456",
                "importRoutes": False,
                "conflictMode": "skip",
            }
        )
        self.assertEqual(re_skip["importedAccounts"], [])
        self.assertEqual(len(re_skip["skippedAccounts"]), 2)

        re_copy = vault.manage(
            {
                "action": "import_bundle",
                "inputPath": str(pack_full),
                "passphrase": "strong-pass-456",
                "importRoutes": False,
                "conflictMode": "copy",
            }
        )
        self.assertEqual(len(re_copy["importedAccounts"]), 2)
        self.assertEqual(len(re_copy["vault"]["accounts"]), 4)


if __name__ == "__main__":
    unittest.main()
