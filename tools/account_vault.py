"""Local DPAPI account vault, local CLI switcher, and portable encrypted bundle (.t3pack) helper."""

import base64
import hashlib
import ipaddress
import json
import os
import re
import secrets
import tempfile
import time
from pathlib import Path

import pywintypes
import win32con
import win32cred
import win32crypt
import win32file
import win32gui
from cryptography.exceptions import InvalidTag
from cryptography.hazmat.primitives.ciphers.aead import AESGCM

APP_ROOT = Path(os.environ["LOCALAPPDATA"]) / "T3AccountManager"
VAULT_ROOT = APP_ROOT / "accounts"
VAULT_FILE = VAULT_ROOT / "vault.dpapi"
BACKUP_DIR = VAULT_ROOT / "cli-backups"
ROUTE_ROOT = APP_ROOT / "routes"
ROUTE_VAULT = ROUTE_ROOT / "upstreams.dpapi"
CORE = Path(os.environ.get("ProgramFiles", r"C:\Program Files")) / "Clash Verge" / "verge-mihomo.exe"
USER_HOME = Path(os.environ.get("USERPROFILE", str(Path.home())))

DRIVERS = ("codex", "antigravity")
SLUG_RE = re.compile(r"^[a-zA-Z][a-zA-Z0-9_-]{0,63}$")
ROUTE_PORTS = {"antigravity": 18082, "codex": 18083}
ALL_ROUTE_SLOTS = {**ROUTE_PORTS, **{f"extra-{n}": n for n in range(18084, 18100)}}
AGY_CRED_TARGET = "gemini:antigravity"
PACK_FORMAT = "t3-account-pack"
PACK_VERSION = 1
SCRYPT_N = 32768
SCRYPT_R = 8
SCRYPT_P = 1


class VaultError(Exception):
    """Only fixed/safe user-facing messages may be surfaced from this error."""


def _dpapi_protect(data: bytes, desc: str) -> bytes:
    return win32crypt.CryptProtectData(data, desc, None, None, None, 1)


def _dpapi_unprotect(blob: bytes) -> bytes:
    return win32crypt.CryptUnprotectData(blob, None, None, None, 1)[1]


def _atomic_write_bytes(path: Path, data: bytes) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as f:
        temp = Path(f.name)
        try:
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        except Exception:
            f.close()
            temp.unlink(missing_ok=True)
            raise
    try:
        os.replace(temp, path)
    finally:
        temp.unlink(missing_ok=True)


def _sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _mask_email(email: str) -> str:
    email = email.strip()
    if "@" not in email:
        return email[:2] + "***" if len(email) > 2 else "***"
    local, domain = email.split("@", 1)
    local_masked = (local[:2] + "***") if len(local) > 2 else (local[:1] + "***")
    if "." in domain:
        host, tld = domain.rsplit(".", 1)
        host_masked = (host[:2] + "***") if len(host) > 2 else (host[:1] + "***")
        return f"{local_masked}@{host_masked}.{tld}"
    return f"{local_masked}@{domain[:2]}***"


def _jwt_email(token: str) -> str:
    parts = token.split(".")
    if len(parts) < 2:
        return ""
    payload = parts[1]
    payload += "=" * (-len(payload) % 4)
    try:
        data = json.loads(base64.urlsafe_b64decode(payload.encode("ascii")).decode("utf-8"))
        if isinstance(data, dict):
            for key in ("email", "preferred_username", "sub"):
                val = data.get(key)
                if isinstance(val, str) and "@" in val:
                    return val.strip()
    except Exception:
        return ""
    return ""


def parse_credential(driver: str, raw_text: str) -> dict:
    """Validate Codex or Antigravity JSON credential and return canonical text, fingerprint, identity and masked hint."""
    if driver not in DRIVERS:
        raise VaultError("不支持的账号类型")
    if not isinstance(raw_text, str) or not raw_text.strip() or len(raw_text.encode("utf-8")) > 512 * 1024:
        raise VaultError("凭据内容为空或大小异常")
    try:
        parsed = json.loads(raw_text)
    except Exception:
        raise VaultError("凭据不是有效的 JSON 格式")
    if not isinstance(parsed, dict):
        raise VaultError("凭据结构无效")

    canonical = json.dumps(parsed, ensure_ascii=False, sort_keys=True)
    cred_hash = _sha256_hex(canonical.encode("utf-8"))

    if driver == "codex":
        tokens = parsed.get("tokens")
        api_key = parsed.get("OPENAI_API_KEY")
        has_tokens = isinstance(tokens, dict) and any(
            isinstance(tokens.get(k), str) and tokens.get(k).strip()
            for k in ("access_token", "refresh_token", "id_token")
        )
        has_key = isinstance(api_key, str) and bool(api_key.strip())
        if not has_tokens and not has_key:
            raise VaultError("Codex auth.json 缺少有效的登录令牌或 API Key")
        email = ""
        account_id = ""
        if isinstance(tokens, dict):
            if isinstance(tokens.get("id_token"), str):
                email = _jwt_email(tokens["id_token"])
            if isinstance(tokens.get("account_id"), str):
                account_id = tokens["account_id"].strip()
        if email:
            identity = f"codex:email:{email.lower()}"
            hint = _mask_email(email)
        elif account_id:
            identity = f"codex:acct:{account_id}"
            hint = f"ID {account_id[:6]}…{account_id[-4:]}" if len(account_id) > 10 else f"ID {account_id}"
        else:
            identity = f"codex:hash:{cred_hash[:16]}"
            hint = "API Key" if has_key else "OAuth"
        return {
            "credential": raw_text.strip(),
            "fingerprint": cred_hash,
            "identity": identity,
            "hint": hint,
            "suggestedName": email,
        }

    # antigravity:
    # 1) Native CLI format: {"token": {"access_token": ..., "refresh_token": ...}, "auth_method": "consumer", "id_token_email": ...}
    # 2) Simplified export format: {"email": "...", "refresh_token": "..."} -> normalize to native consumer format
    token = parsed.get("token")
    has_nested_token = isinstance(token, dict) and any(
        isinstance(token.get(k), str) and token.get(k).strip()
        for k in ("access_token", "refresh_token", "id_token")
    )
    has_str_token = isinstance(token, str) and bool(token.strip())
    raw_refresh = parsed.get("refresh_token")
    raw_access = parsed.get("access_token")
    has_alt = (isinstance(raw_refresh, str) and bool(raw_refresh.strip())) or (
        isinstance(raw_access, str) and bool(raw_access.strip())
    )
    if not (has_nested_token or has_str_token or has_alt):
        raise VaultError("AGY antigravity-oauth-token 缺少有效令牌")

    email = ""
    for k in ("id_token_email", "email"):
        val = parsed.get(k)
        if isinstance(val, str) and val.strip():
            email = val.strip()
            break

    # Convert simplified {"email", "refresh_token"} JSON into native agy consumer credential format
    if not has_nested_token and not has_str_token and isinstance(raw_refresh, str) and raw_refresh.strip():
        normalized = {
            "token": {
                "access_token": raw_access.strip()
                if isinstance(raw_access, str) and raw_access.strip()
                else "expired",
                "token_type": "Bearer",
                "refresh_token": raw_refresh.strip(),
                "expiry": "2000-01-01T00:00:00Z",
                "expires_in": 3599,
            },
            "auth_method": "consumer",
            "id_token_email": email,
        }
        stored_text = json.dumps(normalized, ensure_ascii=False)
        canonical = json.dumps(normalized, ensure_ascii=False, sort_keys=True)
        cred_hash = _sha256_hex(canonical.encode("utf-8"))
    else:
        stored_text = raw_text.strip()

    if email:
        identity = f"antigravity:email:{email.lower()}"
        hint = _mask_email(email)
    else:
        identity = f"antigravity:hash:{cred_hash[:16]}"
        hint = "Google OAuth"
    return {
        "credential": stored_text,
        "fingerprint": cred_hash,
        "identity": identity,
        "hint": hint,
        "suggestedName": email,
    }


def sanitize_slug(driver: str, name: str, existing: set) -> str:
    base = re.sub(r"[^a-zA-Z0-9_-]+", "_", name.strip()).strip("_-")
    if not base or not base[0].isalpha():
        base = f"{driver}_{base}" if base else f"{driver}_acct"
    if base in ("codex", "antigravity"):
        base = f"{base}_1"
    base = base[:56]
    candidate = base
    idx = 2
    while candidate in existing or not SLUG_RE.match(candidate):
        candidate = f"{base[:50]}_{idx}"
        idx += 1
    return candidate


def _codex_auth_path() -> Path:
    return USER_HOME / ".codex" / "auth.json"


def _codex_config_path() -> Path:
    return USER_HOME / ".codex" / "config.toml"


def _agy_auth_path() -> Path:
    return USER_HOME / ".gemini" / "antigravity-cli" / "antigravity-oauth-token"


def _read_agy_keyring() -> str | None:
    try:
        cred = win32cred.CredRead(AGY_CRED_TARGET, win32cred.CRED_TYPE_GENERIC, 0)
        blob = cred.get("CredentialBlob")
        if isinstance(blob, bytes) and blob:
            return blob.decode("utf-8")
        if isinstance(blob, str) and blob:
            return blob
    except pywintypes.error:
        return None
    except UnicodeDecodeError:
        return None
    return None


def _write_agy_keyring(raw_text: str) -> None:
    win32cred.CredWrite(
        {
            "Type": win32cred.CRED_TYPE_GENERIC,
            "TargetName": AGY_CRED_TARGET,
            "UserName": "antigravity",
            "CredentialBlob": raw_text.encode("utf-8"),
            "Persist": win32cred.CRED_PERSIST_LOCAL_MACHINE,
        },
        0,
    )


def _codex_has_custom_auth_config() -> bool:
    cfg = _codex_config_path()
    if not cfg.is_file():
        return False
    try:
        text = cfg.read_text(encoding="utf-8", errors="ignore")
    except OSError:
        return False
    return bool(re.search(r"^\s*requires_openai_auth\s*=\s*false\b", text, re.MULTILINE))


def vault_revision() -> str:
    return _sha256_hex(VAULT_FILE.read_bytes()) if VAULT_FILE.exists() else ""


def load_vault() -> dict:
    if not VAULT_FILE.exists():
        return {"version": 1, "accounts": {}}
    raw = _dpapi_unprotect(VAULT_FILE.read_bytes())
    data = json.loads(raw.decode("utf-8"))
    if not isinstance(data, dict) or not isinstance(data.get("accounts"), dict):
        raise VaultError("本地账号库格式异常")
    return data


def save_vault(data: dict) -> str:
    payload = json.dumps(data, ensure_ascii=False, sort_keys=True).encode("utf-8")
    blob = _dpapi_protect(payload, "T3 account vault")
    _atomic_write_bytes(VAULT_FILE, blob)
    if _dpapi_unprotect(VAULT_FILE.read_bytes()) != payload:
        raise VaultError("账号库回读校验失败")
    return vault_revision()


def _detect_local_cli(accounts: dict) -> dict:
    result = {}
    # Codex
    codex_info = {
        "present": False,
        "fingerprint": "",
        "identity": "",
        "hint": "",
        "matchedAccountId": None,
        "customAuthConfig": _codex_has_custom_auth_config(),
    }
    codex_file = _codex_auth_path()
    if codex_file.is_file():
        try:
            parsed = parse_credential("codex", codex_file.read_text(encoding="utf-8-sig"))
            codex_info.update(
                present=True,
                fingerprint=parsed["fingerprint"],
                identity=parsed["identity"],
                hint=parsed["hint"],
            )
        except (VaultError, OSError):
            pass
    for acc_id, acc in accounts.items():
        if acc.get("driver") == "codex" and codex_info["present"]:
            if acc.get("fingerprint") == codex_info["fingerprint"] or (
                acc.get("identity") and acc.get("identity") == codex_info["identity"]
            ):
                codex_info["matchedAccountId"] = acc_id
                break
    result["codex"] = codex_info

    # Antigravity (prefer keyring since AGY 1.5 uses keyring outside SSH, fallback to file)
    agy_info = {
        "present": False,
        "fingerprint": "",
        "identity": "",
        "hint": "",
        "matchedAccountId": None,
        "keyringSynced": False,
    }
    kr_raw = _read_agy_keyring()
    file_raw = None
    agy_file = _agy_auth_path()
    if agy_file.is_file():
        try:
            file_raw = agy_file.read_text(encoding="utf-8-sig")
        except OSError:
            file_raw = None
    kr_parsed = None
    file_parsed = None
    if kr_raw:
        try:
            kr_parsed = parse_credential("antigravity", kr_raw)
        except VaultError:
            kr_parsed = None
    if file_raw:
        try:
            file_parsed = parse_credential("antigravity", file_raw)
        except VaultError:
            file_parsed = None
    active_agy = kr_parsed or file_parsed
    if active_agy:
        agy_info.update(
            present=True,
            fingerprint=active_agy["fingerprint"],
            identity=active_agy["identity"],
            hint=active_agy["hint"],
            keyringSynced=bool(
                kr_parsed
                and file_parsed
                and (
                    kr_parsed["fingerprint"] == file_parsed["fingerprint"]
                    or kr_parsed["identity"] == file_parsed["identity"]
                )
            ),
        )
        for acc_id, acc in accounts.items():
            if acc.get("driver") == "antigravity" and (
                acc.get("fingerprint") == active_agy["fingerprint"]
                or (acc.get("identity") and acc.get("identity") == active_agy["identity"])
            ):
                agy_info["matchedAccountId"] = acc_id
                break
    result["antigravity"] = agy_info
    return result


def public_state(data: dict) -> dict:
    accounts = data.get("accounts", {})
    local_cli = _detect_local_cli(accounts)
    items = []
    for acc_id, acc in accounts.items():
        driver = acc["driver"]
        matched = local_cli.get(driver, {}).get("matchedAccountId") == acc_id
        items.append(
            {
                "id": acc_id,
                "driver": driver,
                "name": acc["name"],
                "routeKey": acc.get("routeKey", ""),
                "t3InstanceId": acc.get("t3InstanceId", ""),
                "hint": acc.get("hint", ""),
                "identity": acc.get("identity", ""),
                "fingerprint": acc.get("fingerprint", ""),
                "createdAt": acc.get("createdAt", 0),
                "updatedAt": acc.get("updatedAt", 0),
                "localActive": matched,
            }
        )
    items.sort(key=lambda x: (x["driver"] != "codex", x["name"].lower(), x["id"]))
    return {
        "revision": vault_revision(),
        "accounts": items,
        "localCli": local_cli,
    }


def _check_revision(request: dict) -> None:
    expected = request.get("expectedRevision")
    if expected is not None and expected != vault_revision():
        raise VaultError("账号库已变化，请刷新后重试")


def action_upsert(request: dict) -> dict:
    _check_revision(request)
    data = load_vault()
    accounts = data["accounts"]
    driver = request.get("driver", "")
    if driver not in DRIVERS:
        raise VaultError("请选择 Codex 或 Antigravity")
    name = str(request.get("name", "")).strip()
    if not name or len(name) > 80:
        raise VaultError("请填写 1 至 80 字符的账号名称")
    route_key = str(request.get("routeKey", "")).strip()
    if route_key and route_key not in ALL_ROUTE_SLOTS:
        raise VaultError("无效的静态线路标识")
    t3_id = str(request.get("t3InstanceId", "")).strip()
    if t3_id and not SLUG_RE.match(t3_id):
        raise VaultError("无效的 T3 实例 ID")

    acc_id = str(request.get("id", "")).strip()
    if acc_id:
        if not SLUG_RE.match(acc_id):
            raise VaultError("账号 ID 仅支持字母开头及字母、数字、横线或下划线")
    else:
        acc_id = sanitize_slug(driver, name, set(accounts.keys()))

    existing = accounts.get(acc_id)
    now = int(time.time())
    if request.get("keepCredential") and existing:
        if existing["driver"] != driver:
            raise VaultError("不支持更改已有账号的类型")
        cred_info = {
            "credential": existing["credential"],
            "fingerprint": existing["fingerprint"],
            "identity": existing["identity"],
            "hint": existing["hint"],
        }
    else:
        cred_info = parse_credential(driver, request.get("credential", ""))

    # Prevent duplicate t3InstanceId mapping on two different vault entries
    if t3_id:
        for other_id, other in accounts.items():
            if other_id != acc_id and other.get("t3InstanceId") == t3_id:
                other["t3InstanceId"] = ""

    accounts[acc_id] = {
        "id": acc_id,
        "driver": driver,
        "name": name,
        "routeKey": route_key,
        "t3InstanceId": t3_id,
        "credential": cred_info["credential"],
        "fingerprint": cred_info["fingerprint"],
        "identity": cred_info["identity"],
        "hint": cred_info["hint"],
        "createdAt": existing["createdAt"] if existing else now,
        "updatedAt": now,
    }
    save_vault(data)
    state = public_state(data)
    state["accountId"] = acc_id
    return state


def action_set_t3_link(request: dict) -> dict:
    _check_revision(request)
    data = load_vault()
    acc_id = str(request.get("id", "")).strip()
    t3_id = str(request.get("t3InstanceId", "")).strip()
    route_key = request.get("routeKey")
    acc = data["accounts"].get(acc_id)
    if not acc:
        raise VaultError("账号不存在，请刷新")
    if t3_id and not SLUG_RE.match(t3_id):
        raise VaultError("无效的 T3 实例 ID")
    if t3_id:
        for other_id, other in data["accounts"].items():
            if other_id != acc_id and other.get("t3InstanceId") == t3_id:
                other["t3InstanceId"] = ""
    acc["t3InstanceId"] = t3_id
    if route_key is not None:
        rk = str(route_key).strip()
        if rk and rk not in ALL_ROUTE_SLOTS:
            raise VaultError("无效的静态线路标识")
        acc["routeKey"] = rk
    acc["updatedAt"] = int(time.time())
    save_vault(data)
    return public_state(data)


def action_delete(request: dict) -> dict:
    _check_revision(request)
    data = load_vault()
    acc_id = str(request.get("id", "")).strip()
    if acc_id not in data["accounts"]:
        raise VaultError("账号不存在，请刷新")
    del data["accounts"][acc_id]
    save_vault(data)
    return public_state(data)


def action_get_credential(request: dict) -> dict:
    data = load_vault()
    acc_id = str(request.get("id", "")).strip()
    acc = data["accounts"].get(acc_id)
    if not acc:
        raise VaultError("账号不存在，请刷新")
    return {
        "id": acc_id,
        "driver": acc["driver"],
        "name": acc["name"],
        "routeKey": acc.get("routeKey", ""),
        "t3InstanceId": acc.get("t3InstanceId", ""),
        "credential": acc["credential"],
        "hint": acc.get("hint", ""),
        "revision": vault_revision(),
    }


def action_capture_local(request: dict) -> dict:
    driver = request.get("driver", "")
    if driver not in DRIVERS:
        raise VaultError("不支持的账号类型")
    if driver == "codex":
        path = _codex_auth_path()
        if not path.is_file():
            raise VaultError("本机 ~/.codex/auth.json 不存在，请先登录 Codex CLI")
        raw = path.read_text(encoding="utf-8-sig")
    else:
        raw = _read_agy_keyring()
        if not raw:
            path = _agy_auth_path()
            if not path.is_file():
                raise VaultError("未找到本机 AGY CLI 登录凭据，请先登录 AGY")
            raw = path.read_text(encoding="utf-8-sig")
    parsed = parse_credential(driver, raw)
    data = load_vault()
    # Check if identity already exists in vault
    existing_id = ""
    for acc_id, acc in data["accounts"].items():
        if acc["driver"] == driver and (
            acc["identity"] == parsed["identity"] or acc["fingerprint"] == parsed["fingerprint"]
        ):
            existing_id = acc_id
            break
    name = str(request.get("name", "")).strip() or (
        data["accounts"][existing_id]["name"]
        if existing_id
        else f"{'Codex' if driver == 'codex' else 'AGY'} 本机 ({parsed['hint']})"
    )
    req = {
        "id": existing_id,
        "driver": driver,
        "name": name[:80],
        "routeKey": str(request.get("routeKey", "")).strip()
        or (data["accounts"][existing_id].get("routeKey", "") if existing_id else ""),
        "t3InstanceId": data["accounts"][existing_id].get("t3InstanceId", "") if existing_id else "",
        "credential": raw,
    }
    return action_upsert(req)


def _backup_local_cli(driver: str, raw_text: str) -> bool:
    if not raw_text.strip():
        return False
    BACKUP_DIR.mkdir(parents=True, exist_ok=True)
    stamp = int(time.time() * 1000)
    target = BACKUP_DIR / f"{driver}-{stamp}.dpapi"
    blob = _dpapi_protect(raw_text.encode("utf-8"), f"T3 CLI backup {driver}")
    _atomic_write_bytes(target, blob)
    # Retain only latest 10 backups per driver
    files = sorted(BACKUP_DIR.glob(f"{driver}-*.dpapi"))
    for old in files[:-10]:
        old.unlink(missing_ok=True)
    return True


def action_switch_cli(request: dict) -> dict:
    data = load_vault()
    acc_id = str(request.get("id", "")).strip()
    acc = data["accounts"].get(acc_id)
    if not acc:
        raise VaultError("账号不存在，请刷新")
    driver = acc["driver"]
    credential = acc["credential"]
    # Validate before writing
    parsed = parse_credential(driver, credential)
    backup_saved = False
    notice = ""

    if driver == "codex":
        target = _codex_auth_path()
        if target.is_file():
            try:
                old = target.read_text(encoding="utf-8-sig")
                old_parsed = parse_credential("codex", old)
                if old_parsed["fingerprint"] != parsed["fingerprint"]:
                    backup_saved = _backup_local_cli("codex", old)
            except (VaultError, OSError):
                pass
        _atomic_write_bytes(target, (credential + "\n").encode("utf-8"))
        if _codex_has_custom_auth_config():
            notice = "已写入 ~/.codex/auth.json。注意：~/.codex/config.toml 中设置了 requires_openai_auth = false，请确认当前 provider 是否使用官方 OAuth 登录。"
    else:
        target = _agy_auth_path()
        old_kr = _read_agy_keyring()
        old_file = target.read_text(encoding="utf-8-sig") if target.is_file() else None
        old_any = old_kr or old_file
        if old_any:
            try:
                old_parsed = parse_credential("antigravity", old_any)
                if old_parsed["fingerprint"] != parsed["fingerprint"]:
                    backup_saved = _backup_local_cli("antigravity", old_any)
            except (VaultError, OSError):
                pass
        _atomic_write_bytes(target, credential.encode("utf-8"))
        _write_agy_keyring(credential)

    state = public_state(data)
    state["backupSaved"] = backup_saved
    state["notice"] = notice
    return state


def _load_routes_dict() -> dict:
    if not ROUTE_VAULT.exists():
        return {}
    data = json.loads(_dpapi_unprotect(ROUTE_VAULT.read_bytes()).decode("utf-8"))
    return data if isinstance(data, dict) else {}


def _parse_route_entry(raw: str) -> dict:
    host, remote_port, username, password = raw.split(":", 3)
    ipaddress.IPv4Address(host)
    port_num = int(remote_port)
    if not (1 <= port_num <= 65535) or not username or not password:
        raise ValueError("Invalid route")
    return {"host": host, "port": port_num, "username": username, "password": password}


def _stop_owned_bridge_if_running() -> None:
    try:
        import psutil
    except ImportError:
        return
    for proc in psutil.process_iter(["pid", "exe", "cmdline"]):
        try:
            exe = proc.info.get("exe")
            cmdline = proc.info.get("cmdline") or []
            if exe and Path(exe) == CORE and cmdline[1:] == ["-d", str(ROUTE_ROOT), "-f", "-"]:
                proc.terminate()
                proc.wait(5)
        except Exception:
            continue


def _derive_key(passphrase: str, salt: bytes, n: int, r: int, p: int) -> bytes:
    return hashlib.scrypt(
        passphrase.encode("utf-8"),
        salt=salt,
        n=n,
        r=r,
        p=p,
        maxmem=64 * 1024 * 1024,
        dklen=32,
    )


def encrypt_pack(payload: dict, passphrase: str) -> bytes:
    if not isinstance(passphrase, str) or len(passphrase) < 6:
        raise VaultError("请设置至少 6 位迁移口令")
    salt = secrets.token_bytes(16)
    nonce = secrets.token_bytes(12)
    key = _derive_key(passphrase, salt, SCRYPT_N, SCRYPT_R, SCRYPT_P)
    aad = f"{PACK_FORMAT}:{PACK_VERSION}".encode("ascii")
    plaintext = json.dumps(payload, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    ciphertext = AESGCM(key).encrypt(nonce, plaintext, aad)
    envelope = {
        "format": PACK_FORMAT,
        "version": PACK_VERSION,
        "kdf": {
            "name": "scrypt",
            "n": SCRYPT_N,
            "r": SCRYPT_R,
            "p": SCRYPT_P,
            "salt": base64.b64encode(salt).decode("ascii"),
        },
        "cipher": "aes-256-gcm",
        "nonce": base64.b64encode(nonce).decode("ascii"),
        "ciphertext": base64.b64encode(ciphertext).decode("ascii"),
    }
    return (json.dumps(envelope, indent=2) + "\n").encode("utf-8")


def decrypt_pack(raw_bytes: bytes, passphrase: str) -> dict:
    if not isinstance(passphrase, str) or not passphrase:
        raise VaultError("请输入迁移口令")
    try:
        envelope = json.loads(raw_bytes.decode("utf-8-sig"))
    except Exception:
        raise VaultError("无法识别的迁移包文件")
    if (
        not isinstance(envelope, dict)
        or envelope.get("format") != PACK_FORMAT
        or envelope.get("version") != PACK_VERSION
        or envelope.get("cipher") != "aes-256-gcm"
    ):
        raise VaultError("迁移包格式或版本不受支持")
    kdf = envelope.get("kdf") or {}
    if kdf.get("name") != "scrypt":
        raise VaultError("不支持的密钥派生方式")
    n, r, p = int(kdf.get("n", 0)), int(kdf.get("r", 0)), int(kdf.get("p", 0))
    if n < 16384 or n > 131072 or r < 4 or r > 16 or p < 1 or p > 4:
        raise VaultError("迁移包加密参数异常")
    try:
        salt = base64.b64decode(kdf["salt"])
        nonce = base64.b64decode(envelope["nonce"])
        ciphertext = base64.b64decode(envelope["ciphertext"])
    except Exception:
        raise VaultError("迁移包内容损坏")
    key = _derive_key(passphrase, salt, n, r, p)
    aad = f"{PACK_FORMAT}:{PACK_VERSION}".encode("ascii")
    try:
        plaintext = AESGCM(key).decrypt(nonce, ciphertext, aad)
    except InvalidTag:
        raise VaultError("口令错误或迁移包已被篡改")
    payload = json.loads(plaintext.decode("utf-8"))
    if not isinstance(payload, dict) or not isinstance(payload.get("accounts"), list):
        raise VaultError("迁移包数据结构无效")
    return payload


def action_export_bundle(request: dict) -> dict:
    data = load_vault()
    accounts = data["accounts"]
    ids = request.get("accountIds") or []
    if not isinstance(ids, list) or not ids:
        raise VaultError("请至少选择一个要导出的账号")
    selected = []
    linked_route_keys = set()
    for acc_id in ids:
        acc = accounts.get(acc_id)
        if not acc:
            raise VaultError("所选账号已变化，请刷新后重试")
        rk = acc.get("routeKey", "")
        if rk:
            linked_route_keys.add(rk)
        selected.append(
            {
                "id": acc["id"],
                "driver": acc["driver"],
                "name": acc["name"],
                "routeKey": rk,
                "t3InstanceId": acc.get("t3InstanceId", ""),
                "credential": acc["credential"],
                "createdAt": acc.get("createdAt", 0),
                "updatedAt": acc.get("updatedAt", 0),
            }
        )

    include_routes = bool(request.get("includeRoutes", False))
    route_scope = request.get("routeScope", "linked")
    exported_routes = []
    if include_routes:
        routes = _load_routes_dict()
        for key, raw in routes.items():
            if key not in ALL_ROUTE_SLOTS:
                continue
            if route_scope == "linked" and key not in linked_route_keys:
                continue
            try:
                parsed = _parse_route_entry(raw)
            except ValueError:
                continue
            exported_routes.append(
                {
                    "key": key,
                    "localPort": ALL_ROUTE_SLOTS[key],
                    **parsed,
                }
            )

    out_raw = str(request.get("outputPath", "")).strip()
    if not out_raw:
        raise VaultError("请选择导出文件路径")
    out_path = Path(out_raw)
    if not out_path.is_absolute():
        raise VaultError("导出路径必须为绝对路径")

    payload = {
        "exportedAt": int(time.time()),
        "accounts": selected,
        "routes": exported_routes,
    }
    blob = encrypt_pack(payload, str(request.get("passphrase", "")))
    _atomic_write_bytes(out_path, blob)
    return {
        "path": str(out_path),
        "accountCount": len(selected),
        "routeCount": len(exported_routes),
    }


def _plan_route_merge(existing_routes: dict, incoming_routes: list) -> tuple[list, dict]:
    """Return preview entries and key remapping table without mutating existing_routes."""
    existing_by_upstream = {}
    for k, raw in existing_routes.items():
        try:
            p = _parse_route_entry(raw)
            existing_by_upstream[(p["host"], p["port"])] = k
        except ValueError:
            continue

    used_keys = set(existing_routes.keys())
    preview = []
    key_map = {}
    for item in incoming_routes:
        old_key = str(item.get("key", ""))
        host = str(item.get("host", ""))
        port = int(item.get("port", 0))
        if (host, port) in existing_by_upstream:
            mapped = existing_by_upstream[(host, port)]
            conflict = "same_upstream"
        elif old_key in ALL_ROUTE_SLOTS and old_key not in used_keys:
            mapped = old_key
            used_keys.add(mapped)
            conflict = "none"
        else:
            mapped = next((k for k in ALL_ROUTE_SLOTS if k not in used_keys), "")
            if mapped:
                used_keys.add(mapped)
            conflict = "port_taken"
        if old_key and mapped:
            key_map[old_key] = mapped
        preview.append(
            {
                "key": old_key,
                "mappedKey": mapped,
                "localPort": ALL_ROUTE_SLOTS.get(mapped, 0),
                "host": host,
                "port": port,
                "conflict": conflict,
            }
        )
    return preview, key_map


def action_inspect_bundle(request: dict) -> dict:
    in_raw = str(request.get("inputPath", "")).strip()
    if not in_raw:
        raise VaultError("请选择迁移包文件")
    in_path = Path(in_raw)
    if not in_path.is_file():
        raise VaultError("找不到指定的迁移包文件")
    payload = decrypt_pack(in_path.read_bytes(), str(request.get("passphrase", "")))

    data = load_vault()
    existing_accounts = data["accounts"]
    existing_routes = _load_routes_dict()
    route_preview, _ = _plan_route_merge(existing_routes, payload.get("routes") or [])

    acc_preview = []
    for item in payload.get("accounts") or []:
        driver = item.get("driver", "")
        parsed = parse_credential(driver, item.get("credential", ""))
        acc_id = str(item.get("id", "")).strip()
        conflict = "none"
        existing_id = ""
        existing_name = ""
        if acc_id in existing_accounts:
            conflict = "id"
            existing_id = acc_id
            existing_name = existing_accounts[acc_id]["name"]
        else:
            for eid, eacc in existing_accounts.items():
                if eacc["driver"] == driver and (
                    eacc["identity"] == parsed["identity"]
                    or eacc["fingerprint"] == parsed["fingerprint"]
                ):
                    conflict = "identity"
                    existing_id = eid
                    existing_name = eacc["name"]
                    break
        acc_preview.append(
            {
                "id": acc_id,
                "driver": driver,
                "name": str(item.get("name", "")).strip() or acc_id,
                "routeKey": str(item.get("routeKey", "")).strip(),
                "hint": parsed["hint"],
                "conflict": conflict,
                "existingId": existing_id,
                "existingName": existing_name,
            }
        )
    return {
        "exportedAt": payload.get("exportedAt", 0),
        "accounts": acc_preview,
        "routes": route_preview,
    }


def action_import_bundle(request: dict) -> dict:
    in_raw = str(request.get("inputPath", "")).strip()
    if not in_raw:
        raise VaultError("请选择迁移包文件")
    in_path = Path(in_raw)
    if not in_path.is_file():
        raise VaultError("找不到指定的迁移包文件")
    conflict_mode = request.get("conflictMode", "skip")
    if conflict_mode not in ("skip", "overwrite", "copy"):
        raise VaultError("无效的冲突处理策略")
    import_routes = bool(request.get("importRoutes", False))
    selected_ids = request.get("selectedIds")
    if selected_ids is not None and not isinstance(selected_ids, list):
        raise VaultError("无效的导入选择列表")

    payload = decrypt_pack(in_path.read_bytes(), str(request.get("passphrase", "")))
    data = load_vault()
    accounts = data["accounts"]

    imported_routes = 0
    remapped_routes = {}
    incoming_routes = payload.get("routes") or []
    if import_routes and incoming_routes:
        ROUTE_ROOT.mkdir(parents=True, exist_ok=True)
        route_lock = win32file.CreateFile(
            str(ROUTE_ROOT / "manager.lock"),
            win32file.GENERIC_WRITE,
            0,
            None,
            win32file.OPEN_ALWAYS,
            0,
            None,
        )
        try:
            existing_routes = _load_routes_dict()
            route_preview, key_map = _plan_route_merge(existing_routes, incoming_routes)
            updated_routes = dict(existing_routes)
            for item, plan in zip(incoming_routes, route_preview):
                target_key = plan["mappedKey"]
                if not target_key:
                    continue
                host = str(ipaddress.IPv4Address(str(item["host"])))
                port = int(item["port"])
                username = str(item["username"])
                password = str(item["password"])
                if not (1 <= port <= 65535) or not username or not password or ":" in username:
                    continue
                entry = f"{host}:{port}:{username}:{password}"
                if plan["conflict"] == "same_upstream" and conflict_mode != "overwrite":
                    remapped_routes[plan["key"]] = target_key
                    continue
                updated_routes[target_key] = entry
                remapped_routes[plan["key"]] = target_key
                imported_routes += 1
            if updated_routes != existing_routes:
                _stop_owned_bridge_if_running()
                blob = _dpapi_protect(
                    json.dumps(updated_routes).encode("utf-8"), "T3 routes"
                )
                _atomic_write_bytes(ROUTE_VAULT, blob)
            key_map_final = {**key_map, **remapped_routes}
        finally:
            route_lock.Close()
    else:
        key_map_final = {}

    imported_accounts = []
    skipped_accounts = []
    now = int(time.time())
    for item in payload.get("accounts") or []:
        raw_id = str(item.get("id", "")).strip()
        if selected_ids is not None and raw_id not in selected_ids:
            continue
        driver = item.get("driver", "")
        parsed = parse_credential(driver, item.get("credential", ""))
        name = str(item.get("name", "")).strip() or raw_id or driver
        old_rk = str(item.get("routeKey", "")).strip()
        rk = key_map_final.get(old_rk, old_rk if old_rk in ALL_ROUTE_SLOTS else "")

        # Detect conflict by ID or identity
        existing_match_id = ""
        if raw_id in accounts:
            existing_match_id = raw_id
        else:
            for eid, eacc in accounts.items():
                if eacc["driver"] == driver and (
                    eacc["identity"] == parsed["identity"]
                    or eacc["fingerprint"] == parsed["fingerprint"]
                ):
                    existing_match_id = eid
                    break

        if existing_match_id:
            if conflict_mode == "skip":
                skipped_accounts.append(raw_id or name)
                continue
            elif conflict_mode == "overwrite":
                target_id = existing_match_id
                t3_id = accounts[target_id].get("t3InstanceId", "")
            else:  # copy
                target_id = sanitize_slug(driver, raw_id or name, set(accounts.keys()))
                t3_id = ""
                if name == accounts[existing_match_id]["name"]:
                    name = f"{name} (导入)"
        else:
            target_id = (
                raw_id
                if raw_id and SLUG_RE.match(raw_id) and raw_id not in accounts
                else sanitize_slug(driver, name, set(accounts.keys()))
            )
            t3_id = ""

        accounts[target_id] = {
            "id": target_id,
            "driver": driver,
            "name": name[:80],
            "routeKey": rk,
            "t3InstanceId": t3_id,
            "credential": parsed["credential"],
            "fingerprint": parsed["fingerprint"],
            "identity": parsed["identity"],
            "hint": parsed["hint"],
            "createdAt": accounts[target_id]["createdAt"] if target_id in accounts else now,
            "updatedAt": now,
        }
        imported_accounts.append(target_id)

    if imported_accounts:
        save_vault(data)
    return {
        "importedAccounts": imported_accounts,
        "skippedAccounts": skipped_accounts,
        "importedRoutes": imported_routes,
        "remappedRoutes": remapped_routes,
        "vault": public_state(data),
    }


def action_pick_file(request: dict) -> dict:
    mode = request.get("mode", "open")
    filter_spec = request.get("filter") or "T3 账号迁移包 (*.t3pack)\0*.t3pack\0所有文件 (*.*)\0*.*\0"
    default_name = str(request.get("defaultName", "")).strip()
    try:
        if mode == "save":
            fname, _, _ = win32gui.GetSaveFileNameW(
                File=default_name or "t3-accounts.t3pack",
                Filter=filter_spec,
                DefExt="t3pack",
                Flags=win32con.OFN_OVERWRITEPROMPT | win32con.OFN_PATHMUSTEXIST | win32con.OFN_NOCHANGEDIR,
            )
        else:
            fname, _, _ = win32gui.GetOpenFileNameW(
                Filter=filter_spec,
                Flags=win32con.OFN_FILEMUSTEXIST | win32con.OFN_PATHMUSTEXIST | win32con.OFN_NOCHANGEDIR,
            )
        return {"path": fname or None}
    except pywintypes.error:
        return {"path": None}


def action_import_credential_text(request: dict) -> dict:
    """Import a single credential JSON object or an array of credential objects (e.g. AGY refresh_token export)."""
    driver = request.get("driver", "")
    if driver not in DRIVERS:
        raise VaultError("请选择 Codex 或 Antigravity")
    raw_content = request.get("content", "")
    if not isinstance(raw_content, str) or not raw_content.strip():
        raise VaultError("凭据文件内容为空")
    try:
        parsed_top = json.loads(raw_content)
    except Exception:
        raise VaultError("凭据文件不是有效的 JSON 格式")

    route_key = str(request.get("routeKey", "")).strip()
    if route_key and route_key not in ALL_ROUTE_SLOTS:
        raise VaultError("无效的静态线路标识")
    custom_name = str(request.get("name", "")).strip()

    if isinstance(parsed_top, list):
        if not parsed_top:
            raise VaultError("凭据数组为空")
        items = parsed_top
    elif isinstance(parsed_top, dict):
        items = [parsed_top]
    else:
        raise VaultError("不支持的凭据 JSON 结构")

    data = load_vault()
    accounts = data["accounts"]
    imported_ids = []
    now = int(time.time())

    for idx, entry in enumerate(items):
        if not isinstance(entry, dict):
            raise VaultError("凭据列表中包含无效条目")
        cred_info = parse_credential(driver, json.dumps(entry, ensure_ascii=False))
        # Match existing account by identity or fingerprint to avoid duplicates
        existing_id = ""
        for eid, eacc in accounts.items():
            if eacc["driver"] == driver and (
                eacc["identity"] == cred_info["identity"]
                or eacc["fingerprint"] == cred_info["fingerprint"]
            ):
                existing_id = eid
                break
        suggested = str(entry.get("name") or cred_info.get("suggestedName") or "").strip()
        if len(items) == 1 and custom_name:
            name = custom_name
        elif custom_name and len(items) > 1:
            name = suggested or f"{custom_name} #{idx + 1}"
        else:
            name = suggested or f"{'Codex' if driver == 'codex' else 'AGY'} ({cred_info['hint']})"
        name = name[:80]

        if existing_id:
            acc_id = existing_id
            prev = accounts[acc_id]
            accounts[acc_id] = {
                **prev,
                "name": custom_name if (len(items) == 1 and custom_name) else prev["name"],
                "routeKey": route_key or prev.get("routeKey", ""),
                "credential": cred_info["credential"],
                "fingerprint": cred_info["fingerprint"],
                "identity": cred_info["identity"],
                "hint": cred_info["hint"],
                "updatedAt": now,
            }
        else:
            slug_seed = (
                suggested.split("@")[0] if "@" in suggested else name
            )
            acc_id = sanitize_slug(driver, f"{driver}_{slug_seed}", set(accounts.keys()))
            accounts[acc_id] = {
                "id": acc_id,
                "driver": driver,
                "name": name,
                "routeKey": route_key,
                "t3InstanceId": "",
                "credential": cred_info["credential"],
                "fingerprint": cred_info["fingerprint"],
                "identity": cred_info["identity"],
                "hint": cred_info["hint"],
                "createdAt": now,
                "updatedAt": now,
            }
        imported_ids.append(acc_id)

    save_vault(data)
    state = public_state(data)
    state["importedIds"] = imported_ids
    return state


def manage(request: dict) -> dict:
    action = request.get("action")
    if action == "list":
        return public_state(load_vault())
    if action == "upsert":
        return action_upsert(request)
    if action == "import_credential_text":
        return action_import_credential_text(request)
    if action == "set_t3_link":
        return action_set_t3_link(request)
    if action == "delete":
        return action_delete(request)
    if action == "get_credential":
        return action_get_credential(request)
    if action == "capture_local":
        return action_capture_local(request)
    if action == "switch_cli":
        return action_switch_cli(request)
    if action == "export_bundle":
        return action_export_bundle(request)
    if action == "inspect_bundle":
        return action_inspect_bundle(request)
    if action == "import_bundle":
        return action_import_bundle(request)
    if action == "pick_file":
        return action_pick_file(request)
    raise VaultError("未知的账号库操作")


def desktop_request(request: dict) -> None:
    VAULT_ROOT.mkdir(parents=True, exist_ok=True)
    # File dialog does not require holding vault lock while waiting for user
    if request.get("action") == "pick_file":
        try:
            result = manage(request)
        except VaultError as exc:
            result = {"error": str(exc)}
        except Exception:
            result = {"error": "打开文件对话框失败"}
        print(json.dumps(result, ensure_ascii=False))
        return

    try:
        lock = win32file.CreateFile(
            str(VAULT_ROOT / "vault.lock"),
            win32file.GENERIC_WRITE,
            0,
            None,
            win32file.OPEN_ALWAYS,
            0,
            None,
        )
        try:
            result = manage(request)
        finally:
            lock.Close()
    except VaultError as exc:
        result = {"error": str(exc)}
    except (OSError, ValueError, KeyError, TypeError, pywintypes.error):
        result = {"error": "账号库忙或读写失败，请检查本机运行环境"}
    print(json.dumps(result, ensure_ascii=False))


def desktop() -> None:
    desktop_request(json.load(os.fdopen(0, "rb")))


if __name__ == "__main__":
    import sys

    if len(sys.argv) > 1 and sys.argv[1] == "desktop":
        desktop()
    else:
        sys.exit("Run via Account Manager desktop mode")
