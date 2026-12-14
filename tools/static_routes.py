"""Local Windows bridge for T3. No proxy credentials in files or arguments in clear text."""

import getpass
import hashlib
import ipaddress
import json
import os
import socket
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pywintypes
import win32crypt

ROOT = Path(os.environ["LOCALAPPDATA"]) / "T3AccountManager" / "routes"
CORE = Path(os.environ["ProgramFiles"]) / "Clash Verge" / "verge-mihomo.exe"
VAULT = ROOT / "upstreams.dpapi"
PORTS = {"antigravity": 18082, "codex": 18083}
SITES = ("https://api.ipify.org", "https://checkip.amazonaws.com")
BRIDGE_ERRORS = (
    OSError,
    ValueError,
    RuntimeError,
    subprocess.SubprocessError,
    TimeoutError,
)
CONFIG_ERRORS = (*BRIDGE_ERRORS, KeyError, TypeError, ImportError, pywintypes.error)


def ports(routes):
    allowed = {**PORTS, **{f"extra-{n}": n for n in range(18084, 18100)}}
    if not routes or not routes.keys() <= allowed.keys():
        raise ValueError("Invalid routes")
    return {key: port for key, port in allowed.items() if key in routes}


def config(routes):
    proxies = [{"name": "front", "type": "http", "server": "127.0.0.1", "port": 7897}]
    listeners = []
    for name, port in ports(routes).items():
        host, remote_port, username, password = routes[name].split(":", 3)
        if not username or not password or not 0 < int(remote_port) <= 65535:
            raise ValueError("Invalid upstream")
        proxies.append(
            {
                "name": name,
                "type": "socks5",
                "server": str(ipaddress.IPv4Address(host)),
                "port": int(remote_port),
                "username": username,
                "password": password,
                "dialer-proxy": "front",
            }
        )
        listeners.append(
            {
                "name": "in-" + name,
                "type": "http",
                "listen": "127.0.0.1",
                "port": port,
                "proxy": name,
            }
        )
    return json.dumps(
        {
            "mode": "rule",
            "log-level": "silent",
            "allow-lan": False,
            "rules": ["MATCH,REJECT"],
            "proxies": proxies,
            "listeners": listeners,
        }
    ).encode()


def encrypt(routes):
    config(routes)
    return win32crypt.CryptProtectData(
        json.dumps(routes).encode(), "T3 routes", None, None, None, 1
    )


def save(routes):
    blob = encrypt(routes)
    ROOT.mkdir(parents=True, exist_ok=True)
    with VAULT.open("xb") as f:
        f.write(blob)


def load():
    return json.loads(
        win32crypt.CryptUnprotectData(VAULT.read_bytes(), None, None, None, 1)[1]
    )


def external_ip(port, site):
    result = subprocess.run(
        [
            Path(os.environ["SystemRoot"]) / "System32/curl.exe",
            "-q",
            "-fsS",
            "--max-time",
            "15",
            "--noproxy",
            "localhost",
            "--proxy",
            f"http://127.0.0.1:{port}",
            site,
        ],
        check=False,
        capture_output=True,
        creationflags=subprocess.CREATE_NO_WINDOW,
        timeout=20,
    )
    try:
        address = str(ipaddress.ip_address(result.stdout.decode("ascii").strip()))
    except ValueError:
        address = "unavailable"
    return address if result.returncode == 0 and address != "unavailable" else None


def measure(routes):
    with ThreadPoolExecutor(max_workers=4) as pool:
        tests = {
            key: [pool.submit(external_ip, port, site) for site in SITES]
            for key, port in ports(routes).items()
        }
        return {key: [job.result() for job in jobs] for key, jobs in tests.items()}


def verify(routes):
    valid = True
    for key, results in measure(routes).items():
        for site, ip in zip(SITES, results):
            matched = ip == routes[key].split(":")[0]
            print(key, ports(routes)[key], site, ip, "OK" if matched else "FAILED")
            valid &= matched
    return valid


def start(routes, quiet=False):
    for port in ports(routes).values():
        with socket.socket() as sock:
            sock.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
            sock.bind(("127.0.0.1", port))
    # Supply configuration through an anonymous pipe, never via argv or a YAML file.
    proc = subprocess.Popen(
        [CORE, "-d", ROOT, "-f", "-"],
        stdin=subprocess.PIPE,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        creationflags=subprocess.CREATE_NO_WINDOW,
        env={k: v for k, v in os.environ.items() if not k.upper().startswith("CLASH_")},
    )
    with proc.stdin:
        proc.stdin.write(config(routes))
    try:
        for _ in range(40):
            if proc.poll() is not None:
                raise RuntimeError("Bridge exited")
            try:
                for port in ports(routes).values():
                    with socket.create_connection(("127.0.0.1", port), timeout=0.2):
                        pass
                if not quiet:
                    print("T3 bridge PID", proc.pid)
                return proc
            except OSError:
                time.sleep(0.15)
        raise TimeoutError("Bridge startup timed out")
    except Exception:
        if proc.poll() is None:
            proc.terminate()
        raise


def ensure(routes):
    if not available(7897):
        raise RuntimeError("Clash unavailable")
    if not any(available(p) for p in ports(routes).values()):
        start(routes)
    return verify(routes)


def available(port):
    with socket.socket() as sock:
        sock.settimeout(1)
        return sock.connect_ex(("127.0.0.1", port)) == 0


class RouteError(Exception):
    """Only fixed messages from this class may be shown to the user."""


def owner(routes):
    import psutil

    expected = set(ports(routes).values())
    listeners = {
        c.laddr.port: c.pid
        for c in psutil.net_connections("tcp")
        if c.status == psutil.CONN_LISTEN
        and c.laddr.ip == "127.0.0.1"
        and c.laddr.port in expected
    }
    if not listeners and not any(available(p) for p in expected):
        return None
    if set(listeners) == expected and len(set(listeners.values())) == 1:
        pid = next(iter(listeners.values()))
        if pid:
            proc = psutil.Process(pid)
            if Path(proc.exe()) == CORE and proc.cmdline()[1:] == [
                "-d",
                str(ROOT),
                "-f",
                "-",
            ]:
                return proc
    raise RouteError("入口被占用或桥接不完整，未操作其他进程")


def revision():
    return hashlib.sha256(VAULT.read_bytes()).hexdigest() if VAULT.exists() else ""


def replace_route(routes, request):
    key = request["key"]
    if not key:
        key = next(
            (
                k
                for k in [*PORTS, *(f"extra-{n}" for n in range(18084, 18100))]
                if k not in routes
            ),
            None,
        )
        if not key:
            raise RouteError("已达到本机静态线路上限")
    elif key not in routes:
        raise RouteError("线路已变化，请刷新")
    host, port = request["host"], request["port"]
    username, password = request["username"], request["password"]
    try:
        valid = ipaddress.IPv4Address(host).is_global and 1 <= port <= 65535
    except ValueError:
        valid = False
    if not valid or ":" in username or any(ord(c) < 32 for c in username + password):
        raise RouteError("请核对公网 IPv4、端口和认证信息")
    if not username or not password:
        raise RouteError("修改或新增线路时请填写用户名和密码")
    updated = {**routes, key: f"{host}:{port}:{username}:{password}"}
    if updated == routes:
        raise RouteError("线路没有变化")
    return key, updated


def apply_change(routes, request):
    key, updated = replace_route(routes, request)
    encrypted = encrypt(updated)
    proc = owner(routes) if routes else None
    if request["revision"] != revision():
        raise RouteError("配置已变化，请刷新")
    with tempfile.NamedTemporaryFile(dir=ROOT, delete=False) as f:
        path = Path(f.name)
    try:
        path.write_bytes(encrypted)
        if proc:
            proc.terminate()
            proc.wait(5)
        child = None
        try:
            child = start(updated, quiet=True)
            readings = measure({key: updated[key]})
            if (
                readings[key] != [request["host"]] * len(SITES)
                or child.poll() is not None
            ):
                raise ValueError("verification failed")
            if request["revision"] != revision():
                raise ValueError("stale settings")
            os.replace(path, VAULT)
            return updated, readings
        except BRIDGE_ERRORS:
            if child and child.poll() is None:
                child.terminate()
                child.wait(5)
            if proc:
                try:
                    start(routes, quiet=True)
                except BRIDGE_ERRORS:
                    raise RouteError("未保存，原桥接恢复失败，请检查端口并重试")
            raise RouteError("启动或双站验证失败，未保存新线路")
    finally:
        path.unlink(missing_ok=True)


def manage(request):
    import psutil

    action = request["action"]
    version = revision()
    routes = load() if version else {}
    if routes:
        config(routes)
    front = available(7897)
    readings = {}
    warning = ""
    running = False
    if action == "save":
        if not front:
            raise RouteError("请先启动 Clash 7897")
        routes, readings = apply_change(routes, request)
        version = revision()
        running = True
    elif action in ("ensure", "verify"):
        if routes and front:
            try:
                if owner(routes) is None:
                    start(routes, quiet=True)
                running = True
            except RouteError as exc:
                warning = str(exc)
            except (*BRIDGE_ERRORS, psutil.Error):
                warning = "桥接启动或进程检查失败，请检查端口和本机依赖"
            if running and action == "verify":
                readings = measure(routes)
        elif not front:
            warning = "Clash 7897 不可达，请启动后重试"
    else:
        raise RouteError("未知操作")
    if version != revision():
        raise RouteError("配置已变化，请刷新")
    items = []
    for key, local in (ports(routes) if routes else {}).items():
        host, port, *_ = routes[key].split(":", 3)
        items.append(
            {
                "key": key,
                "local": local,
                "host": host,
                "port": int(port),
                "results": readings.get(key, []),
            }
        )
    return {
        "revision": version,
        "front": front,
        "running": running,
        "warning": warning,
        "items": items,
    }


def desktop():
    import psutil
    import win32file

    ROOT.mkdir(parents=True, exist_ok=True)
    try:
        lock = win32file.CreateFile(
            str(ROOT / "manager.lock"),
            win32file.GENERIC_WRITE,
            0,
            None,
            win32file.OPEN_ALWAYS,
            0,
            None,
        )
        try:
            result = manage(json.load(sys.stdin))
        finally:
            lock.Close()
    except RouteError as exc:
        result = {"error": str(exc)}
    except (*CONFIG_ERRORS, psutil.Error):
        result = {"error": "线路忙或读取失败，请检查本机加密配置和运行环境"}
    print(json.dumps(result))


if __name__ == "__main__":
    try:
        action = sys.argv[1] if len(sys.argv) > 1 else "start"
        if action == "desktop":
            desktop()
        elif action == "init" and sys.stdin.isatty():
            save(
                {
                    name: getpass.getpass(name + " IP:port:user:password ")
                    for name in PORTS
                }
            )
        elif action == "start":
            start(load())
        elif action == "verify":
            sys.exit(0 if verify(load()) else 1)
        elif action == "ensure":
            sys.exit(0 if ensure(load()) else 1)
        else:
            sys.exit("Use init in a terminal, start, verify or ensure")
    except CONFIG_ERRORS as exc:
        sys.exit("Static bridge failed: " + type(exc).__name__)
