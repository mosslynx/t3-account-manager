"""Apply or undo both T3 routes while the desktop service is stopped."""

import json
import os
import sys
import tempfile
from pathlib import Path

import win32file

from static_routes import PORTS, load, verify


KEYS = ("HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY")
OLD = "http://127.0.0.1:18080"
LOCAL = {name: f"http://127.0.0.1:{port}" for name, port in PORTS.items()}


def prepare(settings, undo=None):
    previous = {}
    counts = dict.fromkeys(PORTS, 0)
    for key, account in settings["providerInstances"].items():
        driver = account.get("driver")
        if driver not in PORTS:
            continue
        counts[driver] += 1
        env = account.get("environment", [])
        fields = [x for x in env if x["name"].upper() in KEYS]
        if fields and (len(fields) != 3 or {x["name"] for x in fields} != set(KEYS)
                       or any(x.get("sensitive") or set(x) - {"name", "value", "sensitive"}
                              for x in fields)):
            raise ValueError("Protected environment")
        target = LOCAL[driver]
        if undo is not None:
            old = undo[key]
            if old["driver"] != driver or not fields or any(x["value"] != target for x in fields):
                raise ValueError("Route changed")
            if old["state"] == "old":
                for item in fields:
                    item["value"] = OLD
            elif old["state"] in ("empty", "missing"):
                account["environment"] = [x for x in env if x not in fields]
                if not account["environment"] and old["state"] == "missing":
                    del account["environment"]
            else:
                raise ValueError("Invalid backup")
        else:
            if fields and any(x["value"] != OLD for x in fields):
                raise ValueError("Unexpected proxy, refusing to overwrite")
            state = "old" if fields else "empty" if "environment" in account else "missing"
            previous[key] = {"state": state, "driver": driver}
            if fields:
                for item in fields:
                    item["value"] = target
            else:
                account["environment"] = env + [
                    dict(name=k, value=target, sensitive=False) for k in KEYS
                ]
    if not all(counts.values()) or (undo is not None and len(undo) != sum(counts.values())):
        raise ValueError("Instance set changed")
    return previous, counts


def bind(directory, restore=False):
    settings = directory / "settings.json"
    backup = directory / "account-manager-routes-undo.json"
    lock = win32file.CreateFile(str(directory / "server-owner.sqlite"), win32file.GENERIC_READ,
                                0, None, win32file.OPEN_EXISTING, 0, None)
    try:
        raw = settings.read_bytes()
        data = json.loads(raw.decode("utf-8-sig"))
        undo = json.loads(backup.read_text(encoding="utf-8")) if restore else None
        previous, counts = prepare(data, undo)
        if not restore:
            if backup.exists():
                if json.loads(backup.read_text(encoding="utf-8")) != previous:
                    raise ValueError("Existing rollback record differs")
            else:
                with backup.open("x", encoding="utf-8") as out:
                    json.dump(previous, out)
                    out.flush()
                    os.fsync(out.fileno())
        with tempfile.NamedTemporaryFile(dir=directory, delete=False) as f:
            temp = Path(f.name)
            try:
                f.write((json.dumps(data, indent=2, ensure_ascii=False) + "\n").encode())
                f.flush()
                os.fsync(f.fileno())
            except Exception:
                f.close()
                temp.unlink(missing_ok=True)
                raise
        try:
            if settings.read_bytes() != raw:
                raise RuntimeError("Concurrent modification")
            os.replace(temp, settings)
        finally:
            temp.unlink(missing_ok=True)
        if json.loads(settings.read_text(encoding="utf-8")) != data:
            raise RuntimeError("Readback mismatch")
        print("Restored" if restore else "Applied", counts)
    finally:
        lock.Close()


if __name__ == "__main__":
    home = Path(os.environ.get("T3CODE_HOME", Path.home() / ".t3"))
    if not home.is_absolute() or sys.argv[1:] not in (["apply"], ["undo"]):
        sys.exit("Use apply or undo with an absolute T3 home")
    restore = sys.argv[1] == "undo"
    if not restore and not verify(load()):
        sys.exit("Route verification failed, no changes")
    try:
        bind(home / "userdata", restore)
    except Exception as exc:
        if getattr(exc, "winerror", None) == 32:
            sys.exit("T3 is running. Exit T3 before changing routes.")
        sys.exit("Unable to confirm settings, please check configuration: " + type(exc).__name__)
