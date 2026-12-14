#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
Session Start Hook - Inject structured context
"""
from __future__ import annotations

# IMPORTANT: Suppress all warnings FIRST
import warnings
warnings.filterwarnings("ignore")

import json
import hashlib
import os
import re
import shlex
import subprocess
import sys
from datetime import datetime, timezone
import tempfile
from io import StringIO
from pathlib import Path
from typing import BinaryIO, Iterator


def _normalize_windows_shell_path(path_str: str) -> str:
    """Normalize Unix-style shell paths to real Windows paths.

    On Windows, shells like Git Bash / MSYS2 / Cygwin may report paths like
    `/d/Users/...` or `/cygdrive/d/Users/...`. `Path.resolve()` will misinterpret
    these as `D:/d/Users...` on drive D: (or similar), breaking repo root
    detection.

    This function is intentionally conservative: it only rewrites patterns that
    unambiguously represent a drive letter mount.
    """
    if not isinstance(path_str, str) or not path_str:
        return path_str

    # Only relevant on Windows; keep other platforms untouched.
    if not sys.platform.startswith("win"):
        return path_str

    p = path_str.strip()

    # Already a Windows drive path (C:\... or C:/...)
    if re.match(r"^[A-Za-z]:[\/]", p):
        return p

    # MSYS/Git-Bash style: /c/Users/... or /d/Work/...
    m = re.match(r"^/([A-Za-z])/(.*)", p)
    if m:
        drive, rest = m.group(1).upper(), m.group(2)
        rest = rest.replace('/', '\\')
        return f"{drive}:\\{rest}"

    # Cygwin style: /cygdrive/c/Users/...
    m = re.match(r"^/cygdrive/([A-Za-z])/(.*)", p)
    if m:
        drive, rest = m.group(1).upper(), m.group(2)
        rest = rest.replace('/', '\\')
        return f"{drive}:\\{rest}"

    # WSL mounted drive (sometimes leaked into env): /mnt/c/Users/...
    m = re.match(r"^/mnt/([A-Za-z])/(.*)", p)
    if m:
        drive, rest = m.group(1).upper(), m.group(2)
        rest = rest.replace('/', '\\')
        return f"{drive}:\\{rest}"

    return path_str


MAX_CONTEXT_CHARS = 4000

RUNTIME_STATUS_VERSION = 1
_LAST_PROJECT_DIR: Path | None = None
_LAST_PLATFORM: str | None = None


def _resolve_project_dir(start: Path) -> Path:
    """Use the same nearest-project/Git boundary as recording and recall."""
    current = start.resolve()
    while True:
        trellis = current / ".trellis"
        # Comparing resolved paths also rejects Windows junctions on Python 3.9.
        if trellis.is_dir() and not trellis.is_symlink() and trellis.resolve() == trellis:
            return current
        if (current / ".git").exists():
            return current
        if current == current.parent:
            return start.resolve()
        current = current.parent


def _antigravity_install_dir() -> Path | None:
    script = Path(__file__).absolute()
    if script.parts[-4:] == (".agents", "hooks", "mini-trellis", "session-start.py"):
        return script.parents[3]
    return None


def _workspace_dir(value: object) -> Path | None:
    if not isinstance(value, str) or not value:
        return None
    try:
        path = Path(_normalize_windows_shell_path(value))
        if path.is_absolute() and path.is_dir():
            return path.resolve()
    except (OSError, RuntimeError, ValueError):
        pass
    return None


def _antigravity_project_dir(install_dir: Path, hook_input: dict) -> Path | None:
    owner = install_dir.resolve()
    if not Path(__file__).resolve().is_relative_to(owner):
        return None
    paths = hook_input.get("workspacePaths")
    if not isinstance(paths, list) or not paths:
        return None
    workspaces: list[Path] = []
    for value in paths:
        workspace = _workspace_dir(value)
        if workspace is None:
            return None
        workspaces.append(workspace)

    # Newer agy supplies cwd. Older payloads identify only the mounted folders.
    cwd = hook_input.get("cwd")
    if cwd is not None and cwd != "":
        current = _workspace_dir(cwd)
        if (
            current is None
            or not any(current.is_relative_to(workspace) for workspace in workspaces)
            or _resolve_project_dir(current) != owner
        ):
            return None
    elif {_resolve_project_dir(workspace) for workspace in workspaces} != {owner}:
        return None
    return owner

# Force UTF-8 on stdin/stdout/stderr on Windows. Default codepage there is
# cp936 / cp1252 / etc. — non-ASCII content (Chinese task names, prd snippets)
# both in stdin (hook payload from host CLI) and stdout (our emitted blocks)
# raises UnicodeDecodeError / UnicodeEncodeError. Equivalent to `python -X utf8`
# but applied per-stream so we don't depend on host CLI's command wiring.
if sys.platform.startswith("win"):
    import io as _io
    for _stream_name in ("stdin", "stdout", "stderr"):
        _stream = getattr(sys, _stream_name, None)
        if _stream is None:
            continue
        if hasattr(_stream, "reconfigure"):
            try:
                _stream.reconfigure(encoding="utf-8", errors="replace")  # type: ignore[union-attr]
            except Exception:
                pass  # Optional Windows stream setup; keep hook startup non-fatal.
        elif hasattr(_stream, "detach"):
            try:
                setattr(sys, _stream_name, _io.TextIOWrapper(_stream.detach(), encoding="utf-8", errors="replace"))
            except Exception:
                pass  # Optional Windows stream setup; keep hook startup non-fatal.



def should_skip_injection() -> bool:
    """Check if any platform's non-interactive flag is set, or if Trellis
    hooks are explicitly disabled via TRELLIS_HOOKS=0 / TRELLIS_DISABLE_HOOKS=1.
    """
    if os.environ.get("TRELLIS_HOOKS") == "0":
        return True
    if os.environ.get("TRELLIS_DISABLE_HOOKS") == "1":
        return True
    non_interactive_vars = [
        "CLAUDE_NON_INTERACTIVE",
        "QODER_NON_INTERACTIVE",
        "FACTORY_NON_INTERACTIVE",
        "CURSOR_NON_INTERACTIVE",
        "GEMINI_NON_INTERACTIVE",
        "KIRO_NON_INTERACTIVE",
        "COPILOT_NON_INTERACTIVE",
        "TRAE_NON_INTERACTIVE",
        "ZCODE_NON_INTERACTIVE",
    ]
    return any(os.environ.get(var) == "1" for var in non_interactive_vars)


def read_file(path: Path, fallback: str = "") -> str:
    try:
        return path.read_text(encoding="utf-8")
    except (FileNotFoundError, PermissionError):
        return fallback


def _repo_relative(repo_root: Path, path: Path) -> str:
    try:
        return path.relative_to(repo_root).as_posix()
    except ValueError:
        return str(path)


def _run_git(repo_root: Path, args: list[str]) -> str:
    try:
        result = subprocess.run(
            ["git", *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=3,
            cwd=str(repo_root),
        )
    except (subprocess.TimeoutExpired, FileNotFoundError, PermissionError):
        return ""
    if result.returncode != 0:
        return ""
    return result.stdout.strip()


def _format_git_state(repo_root: Path) -> str:
    branch = _run_git(repo_root, ["branch", "--show-current"]) or "(detached)"
    dirty_lines = [
        line for line in _run_git(repo_root, ["status", "--porcelain"]).splitlines()
        if line.strip()
    ]
    dirty_text = "clean" if not dirty_lines else f"dirty {len(dirty_lines)} paths"
    return f"Git: branch {branch}; {dirty_text}."


def _task_context(trellis_dir: Path, platform: str | None, payload: dict, source: str) -> str | None:
    """Resolve only this session. The v1 reader owns task parsing and permissions."""
    if source == "clear":
        return None
    root = trellis_dir.parent
    if platform == "antigravity":
        session_id = _session_id_from_hook(payload, ("conversationId", "conversation_id"))
    elif platform in {"claude", "codex"}:
        session_id = _session_id_from_hook(payload, ("session_id", "sessionId", "sessionID"))
        if not session_id:
            return None
    else:
        session_id = None
    if session_id:
        from task_record import HOST_IDS, RecordError, restore_plan  # type: ignore[import-not-found]
        own_id = os.environ.get(HOST_IDS[platform])
        if own_id and own_id != session_id:
            return "STOP: Host session IDs disagree. Verify the original task explicitly."
        try:
            plan = restore_plan(root, platform, session_id)
        except RecordError as exc:
            return f"Task recovery failed: {exc.source or 'selection'} ({exc.status}). STOP and check the original."
        if plan["status"] == "unbound":
            return _explicit_task_context(trellis_dir) if platform == "antigravity" else None
        selected = plan["source"]
        if plan["status"] != "selected":
            return f"Task recovery failed: {selected} ({plan['status']}). STOP and check the original."
        if not selected.casefold().startswith(".trellis/tasks/"):
            preview = plan["excerpt"]
            warning = "STOP: open the original for complete conditions." if plan["excerpt_omitted"] else ""
            return f"Selected plan: {selected} (read-only, no implementation permission).\n{preview}\n{warning}".strip()
        match = re.fullmatch(r"\.trellis/tasks/([a-z0-9][a-z0-9-]*)\.md", selected)
        if not match:
            return f"STOP: Invalid managed task path: {selected}"
        return _managed_task_context(trellis_dir, match.group(1))
    return _explicit_task_context(trellis_dir)


def _explicit_task_context(trellis_dir: Path) -> str | None:
    explicit = Path(os.environ.get("MINI_TRELLIS_TASK_FILE", ""))
    if not explicit.is_absolute() or explicit.parent != trellis_dir / "tasks" or explicit.suffix != ".md":
        return None
    return _managed_task_context(trellis_dir, explicit.stem)


def _managed_task_context(trellis_dir: Path, task_id: str) -> str | None:
    root = trellis_dir.parent
    result = subprocess.run(
        ["node", str(trellis_dir / "scripts" / "task-record.cjs"), str(root), task_id],
        capture_output=True, text=True, encoding="utf-8", timeout=5,
        creationflags=subprocess.CREATE_NO_WINDOW if sys.platform == "win32" else 0,
    )
    if result.returncode != 0:
        return "Task recovery failed: shared reader unavailable. Stop affected work and check the original."
    return result.stdout.strip() or None


def _read_task_context(trellis_dir: Path, platform: str | None, payload: dict, source: str) -> str | None:
    try:
        return _task_context(trellis_dir, platform, payload, source)
    except Exception as exc:
        return f"Task recovery failed ({type(exc).__name__}). Ask the user before inferring the current task."


def _task_hash(context: str | None) -> str | None:
    return hashlib.sha256(context.encode("utf-8")).hexdigest()[:24] if context else None


def _agy_input_key(trellis_dir: Path, payload: dict) -> str | None:
    """Only skip the JS renderer when all inputs are known and unchanged."""
    from task_record import (  # type: ignore[import-not-found]
        HOST_IDS, RecordError, checked_location, checked_path, read_bytes, selected_source, selection_path,
    )
    root = trellis_dir.parent
    session = payload.get("conversationId")
    own_id = os.environ.get(HOST_IDS["antigravity"])
    if not session or (own_id and own_id != session):
        return None
    try:
        source = selected_source(selection_path(root, "antigravity", session))
        if source is None:
            explicit = Path(os.environ.get("MINI_TRELLIS_TASK_FILE", ""))
            if not explicit.is_absolute() or explicit.parent != trellis_dir / "tasks":
                return None
            source = ".trellis/tasks/" + explicit.name
        if not re.fullmatch(r"\.trellis/tasks/[a-z0-9][a-z0-9-]*\.md", source):
            return None
        data, oversized = read_bytes(checked_path(root, source))
        # Watched files can change independently. Always use the authoritative
        # reader for them, even when size and timestamps are identical.
        if oversized or b"- Watch: " in data:
            return None
        reader, oversized = read_bytes(checked_location(root, trellis_dir / "scripts" / "task-record.cjs"))
        if oversized:
            return None
        inputs = [source, os.environ.get("MINI_TRELLIS_PROMPT"), os.environ.get("MINI_TRELLIS_TASK_BUDGET"),
                  hashlib.sha256(data).hexdigest(), hashlib.sha256(reader).hexdigest()]
        return hashlib.sha256(json.dumps(inputs).encode()).hexdigest()
    except (RecordError, OSError, ValueError, RuntimeError):
        return None


# Several hosts export CLAUDE_PROJECT_DIR as a compatibility alias. Prefer
# their own keys for both platform identification and project state.
PROJECT_DIR_ENV = {
    "ZCODE_PROJECT_DIR": "zcode",
    "CURSOR_PROJECT_DIR": "cursor",
    "CODEX_PROJECT_DIR": "codex",
    "CODEBUDDY_PROJECT_DIR": "codebuddy",
    "FACTORY_PROJECT_DIR": "droid",
    "GEMINI_PROJECT_DIR": "gemini",
    "QODER_PROJECT_DIR": "qoder",
    "KIRO_PROJECT_DIR": "kiro",
    "COPILOT_PROJECT_DIR": "copilot",
    "TRAE_PROJECT_DIR": "trae",
    "CLAUDE_PROJECT_DIR": "claude",
}


_HOOK_DIR_PLATFORMS = {
    ".claude": "claude",
    ".cursor": "cursor",
    ".codex": "codex",
    ".gemini": "gemini",
    ".qoder": "qoder",
    ".codebuddy": "codebuddy",
    ".factory": "droid",
    ".kiro": "kiro",
    ".trae": "trae",
    ".zcode": "zcode",
}


def _script_hook_platform() -> str | None:
    parts = Path(sys.argv[0]).parts
    if len(parts) >= 3 and parts[-2:] == ("hooks", "session-start.py"):
        return _HOOK_DIR_PLATFORMS.get(parts[-3])
    return None


def _detect_platform(input_data: dict) -> str | None:
    if _antigravity_install_dir() is not None:
        return "antigravity"
    script_platform = _script_hook_platform()
    if script_platform:
        return script_platform
    if isinstance(input_data.get("cursor_version"), str):
        return "cursor"
    for env_name, platform in PROJECT_DIR_ENV.items():
        if (os.environ.get(env_name) or "").strip():
            return platform
    script_parts = set(Path(sys.argv[0]).parts)
    for host_dir, platform in _HOOK_DIR_PLATFORMS.items():
        if host_dir in script_parts:
            return platform
    return None


def _resolve_context_key(trellis_dir: Path, input_data: dict, platform: str | None) -> str | None:
    scripts_dir = trellis_dir / "scripts"
    if str(scripts_dir) not in sys.path:
        sys.path.insert(0, str(scripts_dir))
    from common.active_task import resolve_context_key  # type: ignore[import-not-found]

    return resolve_context_key(input_data, platform=platform, allow_environment_context=platform not in {"antigravity", "trae"})


def _persist_context_key_for_bash(context_key: str | None) -> None:
    """Expose Trellis session identity to later Claude Code Bash commands.

    Claude Code SessionStart hooks can append exports to CLAUDE_ENV_FILE; those
    variables are then available to Bash tools in the same conversation. Without
    this bridge, `task.py start` has hook stdin during SessionStart but no
    session identity when the AI later runs it as a normal shell command.

    CLAUDE_ENV_FILE is user-owned (conda init, proxy settings, ...) and the host
    shell sources it for every command, so an unconditional append grows it
    without bound — one line per SessionStart forever. Skip the write when the
    *last* existing TRELLIS_CONTEXT_ID export already assigns this value. Last
    wins in shell, so only the final assignment describes the effective state:
    "the value appears somewhere in the file" would wrongly skip after a switch
    A -> B -> A, leaving the shell on B.
    """
    if not context_key:
        return
    env_file = os.environ.get("CLAUDE_ENV_FILE")
    if not env_file:
        return
    export_line = f"export TRELLIS_CONTEXT_ID={shlex.quote(context_key)}"
    try:
        if _last_context_key_export(env_file) == export_line:
            return
        with open(env_file, "a", encoding="utf-8") as handle:
            handle.write(f"{export_line}\n")
    except OSError:
        pass  # Optional shell bridge; keep session-start non-fatal.


def _last_context_key_export(env_file: str) -> str | None:
    """Return the last `export TRELLIS_CONTEXT_ID=` line in env_file, if any.

    A missing file means "no previous export" (the caller then creates it).
    `errors="replace"` matters: a user env file with non-UTF-8 bytes would
    otherwise raise UnicodeDecodeError, which is a ValueError — not an OSError —
    and would escape the caller's non-fatal guard.
    """
    last_export = None
    try:
        with open(env_file, "r", encoding="utf-8", errors="replace") as handle:
            for raw_line in handle:
                stripped = raw_line.strip()
                if stripped.startswith("export TRELLIS_CONTEXT_ID="):
                    last_export = stripped
    except FileNotFoundError:
        return None
    return last_export


def run_script(script_path: Path, context_key: str | None = None) -> str:
    try:
        if script_path.suffix == ".py":
            # Add PYTHONIOENCODING to force UTF-8 in subprocess
            env = os.environ.copy()
            env["PYTHONIOENCODING"] = "utf-8"
            if context_key:
                env["TRELLIS_CONTEXT_ID"] = context_key
            cmd = [sys.executable, "-W", "ignore", str(script_path)]
        else:
            env = os.environ.copy()
            if context_key:
                env["TRELLIS_CONTEXT_ID"] = context_key
            cmd = [str(script_path)]

        result = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=5,
            cwd=script_path.parent.parent.parent,
            env=env,
        )
        return result.stdout if result.returncode == 0 else "No context available"
    except (subprocess.TimeoutExpired, FileNotFoundError, PermissionError):
        return "No context available"


def _load_trellis_config(
    trellis_dir: Path,
    input_data: dict,
    platform: str | None = None,
) -> tuple:
    """Load Trellis config for session-start decisions.

    Returns:
        (is_mono, packages_dict, spec_scope, task_pkg, default_pkg)
    """
    scripts_dir = trellis_dir / "scripts"
    if str(scripts_dir) not in sys.path:
        sys.path.insert(0, str(scripts_dir))

    try:
        from common.active_task import resolve_active_task  # type: ignore[import-not-found]
        from common.config import get_default_package, get_packages, get_spec_scope, is_monorepo  # type: ignore[import-not-found]

        repo_root = trellis_dir.parent
        is_mono = is_monorepo(repo_root)
        packages = get_packages(repo_root) or {}
        scope = get_spec_scope(repo_root)

        # Get active task's package without leaking outer agent identity.
        effective_platform = platform if platform is not None else _detect_platform(input_data)
        task_pkg = None
        current = resolve_active_task(
            repo_root,
            input_data,
            effective_platform,
            allow_environment_context=effective_platform not in {"antigravity", "trae"},
        ).task_path
        if current:
            task_json = repo_root / current / "task.json"
            if task_json.is_file():
                try:
                    data = json.loads(task_json.read_text(encoding="utf-8"))
                    if isinstance(data, dict):
                        tp = data.get("package")
                        if isinstance(tp, str) and tp:
                            task_pkg = tp
                except (json.JSONDecodeError, OSError):
                    pass  # Optional package metadata; fall back to default scope.

        default_pkg = get_default_package(repo_root)
        return is_mono, packages, scope, task_pkg, default_pkg
    except Exception:
        return False, {}, None, None, None


def _check_legacy_spec(trellis_dir: Path, is_mono: bool, packages: dict) -> str | None:
    """Check for legacy spec directory structure in monorepo.

    Returns warning message if legacy structure detected, None otherwise.
    """
    if not is_mono or not packages:
        return None

    spec_dir = trellis_dir / "spec"
    if not spec_dir.is_dir():
        return None

    # Check for legacy flat spec dirs (spec/backend/, spec/frontend/ with index.md)
    has_legacy = False
    for legacy_name in ("backend", "frontend"):
        legacy_dir = spec_dir / legacy_name
        if legacy_dir.is_dir() and (legacy_dir / "index.md").is_file():
            has_legacy = True
            break

    if not has_legacy:
        return None

    # Check which packages are missing spec/<pkg>/ directory
    missing = [
        name for name in sorted(packages.keys())
        if not (spec_dir / name).is_dir()
    ]

    if not missing:
        return None  # All packages have spec dirs

    if len(missing) == len(packages):
        return (
            f"[!] Legacy spec structure detected: found `spec/backend/` or `spec/frontend/` "
            f"but no package-scoped `spec/<package>/` directories.\n"
            f"Monorepo packages: {', '.join(sorted(packages.keys()))}\n"
            f"Please reorganize: `spec/backend/` -> `spec/<package>/backend/`"
        )
    return (
        f"[!] Partial spec migration detected: packages {', '.join(missing)} "
        f"still missing `spec/<pkg>/` directory.\n"
        f"Please complete migration for all packages."
    )


def _resolve_spec_scope(
    is_mono: bool,
    packages: dict,
    scope,
    task_pkg: str | None,
    default_pkg: str | None,
) -> set | None:
    """Resolve which packages should have their specs injected.

    Returns:
        Set of package names to include, or None for full scan.
    """
    if not is_mono or not packages:
        return None  # Single-repo: full scan

    if scope is None:
        return None  # No scope configured: full scan

    if isinstance(scope, str) and scope == "active_task":
        if task_pkg and task_pkg in packages:
            return {task_pkg}
        if default_pkg and default_pkg in packages:
            return {default_pkg}
        return None  # Fallback to full scan

    if isinstance(scope, list):
        valid = set()
        for entry in scope:
            if entry in packages:
                valid.add(entry)
            else:
                print(
                    f"Warning: spec_scope contains unknown package: {entry}, ignoring",
                    file=sys.stderr,
                )

        if valid:
            # Warn if active task is out of scope
            if task_pkg and task_pkg not in valid:
                print(
                    f"Warning: active task package '{task_pkg}' is out of configured spec_scope",
                    file=sys.stderr,
                )
            return valid

        # All entries invalid: fallback chain
        print(
            "Warning: all spec_scope entries invalid, falling back to task/default/full",
            file=sys.stderr,
        )
        if task_pkg and task_pkg in packages:
            return {task_pkg}
        if default_pkg and default_pkg in packages:
            return {default_pkg}
        return None  # Full scan

    return None  # Unknown scope type: full scan


def _collect_spec_index_paths(trellis_dir: Path, allowed_pkgs: set | None) -> list[str]:
    paths: list[str] = []
    guides_index = trellis_dir / "spec" / "guides" / "index.md"
    if guides_index.is_file():
        paths.append(".trellis/spec/guides/index.md")

    spec_dir = trellis_dir / "spec"
    if not spec_dir.is_dir():
        return paths

    for sub in sorted(spec_dir.iterdir()):
        if not sub.is_dir() or sub.name.startswith(".") or sub.name == "guides":
            continue

        index_file = sub / "index.md"
        if index_file.is_file():
            paths.append(f".trellis/spec/{sub.name}/index.md")
            continue

        if allowed_pkgs is not None and sub.name not in allowed_pkgs:
            continue
        for nested in sorted(sub.iterdir()):
            if not nested.is_dir():
                continue
            nested_index = nested / "index.md"
            if nested_index.is_file():
                paths.append(f".trellis/spec/{sub.name}/{nested.name}/index.md")

    return paths


def _session_id_from_hook(
    hook_input: dict,
    keys: tuple[str, ...] = ("session_id", "sessionId", "sessionID", "conversationId", "conversation_id"),
) -> str | None:
    """Return the session id the host put on SessionStart stdin.

    Field names match `resolve_context_key`. An empty or missing value stays
    missing — the hook does not substitute the newest session on disk.
    """
    for key in keys:
        value = hook_input.get(key)
        if isinstance(value, str):
            trimmed = value.strip()
            if trimmed:
                return trimmed
    return None


def _load_knowledge_catalog(repo_root: Path, spec_index_paths: list[str]) -> str:
    try:
        from common.knowledge_catalog import knowledge_catalog  # type: ignore[import-not-found]
    except ModuleNotFoundError as exc:
        if exc.name not in {"common", "common.knowledge_catalog"}:
            raise
        # An inherited hook can run in an older initialized checkout.
        return "Open .trellis/index.md if present, or the relevant .trellis/spec/ index."
    else:
        return knowledge_catalog(repo_root, spec_index_paths)


def _current_state_header(trellis_dir: Path) -> list[str]:
    repo_root = trellis_dir.parent
    try:
        from common.paths import get_developer  # type: ignore[import-not-found]
    except Exception:
        get_developer = None  # type: ignore[assignment]
    developer = get_developer(repo_root) if get_developer else None
    return [f"Developer: {developer or '(not initialized)'}", _format_git_state(repo_root)]


def _build_compact_current_state(trellis_dir: Path, spec_index_paths: list[str]) -> str:
    lines = _current_state_header(trellis_dir)
    entry = _load_knowledge_catalog(trellis_dir.parent, spec_index_paths)
    if entry:
        lines.append(entry)
    return "\n".join(lines)


def _fit_lines_within(text: str, limit: int) -> str:
    if limit <= 0 or not text:
        return ""
    if len(text) <= limit:
        return text
    kept: list[str] = []
    used = 0
    for line in text.splitlines():
        extra = len(line) + (1 if kept else 0)
        if used + extra > limit:
            break
        kept.append(line)
        used += extra
    return "\n".join(kept)


def _assemble_bounded_context(
    session_block: str,
    migration_warning: str | None,
    state_header: list[str],
    catalog_entry: str,
    task_context: str | None,
    guidelines_block: str,
    ready_block: str,
) -> str:
    state_lines = [*state_header, *([catalog_entry] if catalog_entry else [])]
    state_block = "<current-state>\n" + "\n".join(state_lines) + "\n</current-state>"
    task_block = f"<current-task>\n{task_context}\n</current-task>" if task_context else None
    full_blocks = [session_block]
    if migration_warning:
        full_blocks.append(f"<migration-warning>\n{migration_warning}\n</migration-warning>")
    full_blocks.append(state_block)
    if task_block:
        full_blocks.append(task_block)
    full_blocks.extend([guidelines_block, ready_block])
    full_text = "\n\n".join(full_blocks)
    if len(full_text) <= MAX_CONTEXT_CHARS:
        return full_text

    marker = "[mini-trellis context truncated; open .trellis/index.md or .trellis/spec/]"
    bounded_header = [line if len(line) <= 160 else line[:159] + "…" for line in state_header]
    base_state = "<current-state>\n" + "\n".join(bounded_header) + "\n</current-state>"

    def join_required(state_text: str, active_task: str | None) -> str:
        parts = [session_block, state_text]
        if active_task:
            parts.append(active_task)
        parts.extend([guidelines_block, marker, ready_block])
        return "\n\n".join(parts)

    # Reserve complete required blocks first so tags and recovery instructions stay intact.
    if task_context and len(join_required(base_state, task_block)) > MAX_CONTEXT_CHARS:
        location = re.search(r"\.trellis/tasks/[a-z0-9-]+\.md", task_context)
        original = location.group() if location else "the selected original with task context"
        task_block = f"<current-task>\nSTOP: Constraints exceed the preview budget. Read {original}.\n</current-task>"

    base_text = join_required(base_state, task_block)
    remaining = MAX_CONTEXT_CHARS - len(base_text)
    if remaining > 1 and catalog_entry:
        fitted_catalog = _fit_lines_within(catalog_entry, remaining - 1)
        if fitted_catalog:
            state_with_catalog = (
                "<current-state>\n"
                + "\n".join([*bounded_header, fitted_catalog])
                + "\n</current-state>"
            )
            return join_required(state_with_catalog, task_block)
    if len(base_text) <= MAX_CONTEXT_CHARS:
        return base_text
    # Extreme defensive cap if static framing alone ever exceeds MAX_CONTEXT_CHARS.
    minimal = "\n\n".join([session_block, guidelines_block, marker, ready_block])
    return minimal[:MAX_CONTEXT_CHARS]


def _write_runtime_status(trellis_dir: Path, platform: str | None, status: str, output_chars: int = 0, error_category: str | None = None, context_key: str | None = None, content_hash: str | None = None, source: str | None = None) -> None:
    """Write bounded diagnostic metadata; injected text is never persisted."""
    try:
        host = {"claude": "claude-code", "droid": "factory"}.get(platform or "", platform or "unknown")
        target = trellis_dir / ".runtime" / "hooks" / f"{host}.json"
        if not target.resolve().is_relative_to(trellis_dir.parent.resolve()):
            raise OSError("hook diagnostics escape the project")
        target.parent.mkdir(parents=True, exist_ok=True)
        payload = {"schema": 1, "platform": host, "last_hook_at": datetime.now(timezone.utc).isoformat(), "last_status": status, "last_output_chars": max(0, int(output_chars))}
        if status == "ok" and output_chars > 0:
            payload["last_injection_at"] = payload["last_hook_at"]
            payload["last_injection_chars"] = output_chars
        else:
            # A deduplicated startup emits zero characters. Keep the previous
            # successful injection separately, without copying any prompt text.
            try:
                if not target.is_symlink() and target.is_file() and target.stat().st_size <= 65536:
                    old = _read_context_state(target)
                    stamp = old.get("last_injection_at")
                    chars = old.get("last_injection_chars")
                    if old.get("last_status") == "ok":
                        stamp, chars = old.get("last_hook_at"), old.get("last_output_chars")
                    if isinstance(stamp, str) and len(stamp) <= 64 and type(chars) is int and chars > 0:
                        payload.update(last_injection_at=stamp, last_injection_chars=chars)
            except OSError:
                pass
        if error_category: payload["last_error_category"] = error_category
        if content_hash: payload["last_content_hash"] = content_hash
        if source: payload["last_source"] = source
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=target.parent,
                                         prefix=".hook-", delete=False) as handle:
            temp = Path(handle.name)
            handle.write(json.dumps(payload, sort_keys=True) + "\n")
        try:
            os.replace(temp, target)
        finally:
            temp.unlink(missing_ok=True)
    except (OSError, TypeError, ValueError):
        print("mini-trellis: hook diagnostic write failed (state-write)", file=sys.stderr)


def _main_impl():
    global _LAST_PROJECT_DIR, _LAST_PLATFORM
    _LAST_PROJECT_DIR = None
    _LAST_PLATFORM = None
    antigravity_dir = _antigravity_install_dir()
    if should_skip_injection():
        if antigravity_dir is not None:
            print("{}", flush=True)
        return

    try:
        hook_input = json.loads(sys.stdin.read())
        if not isinstance(hook_input, dict):
            hook_input = {}
    except (json.JSONDecodeError, ValueError):
        hook_input = {}

    platform = _detect_platform(hook_input)
    _LAST_PLATFORM = platform
    # Native host input must not select an inherited outer agent's workspace.
    if antigravity_dir is not None:
        project_dir = _antigravity_project_dir(antigravity_dir, hook_input)
        if project_dir is None:
            print("{}", flush=True)
            return
    elif _script_hook_platform() in {"claude", "codex"}:
        # A hook installed in one checkout must never read another checkout's state.
        owner = Path(__file__).absolute().parents[2].resolve()
        if not Path(__file__).resolve().is_relative_to(owner):
            print("{}", flush=True)
            return
        own_dir = os.environ.get("CODEX_PROJECT_DIR" if platform == "codex" else "CLAUDE_PROJECT_DIR")
        for value in [hook_input.get("cwd") or str(Path.cwd()), own_dir]:
            if not value:
                continue
            location = _workspace_dir(value)
            if location is None or _resolve_project_dir(location) != owner:
                print("{}", flush=True)
                return
        project_dir = owner
    else:
        project_dir = None
        for var, env_platform in PROJECT_DIR_ENV.items():
            if env_platform != platform:
                continue
            val = (os.environ.get(var) or "").strip()
            if val:
                project_dir = Path(_normalize_windows_shell_path(val)).resolve()
                break
        if project_dir is None:
            raw_cwd = hook_input.get("cwd")
            cwd_val = raw_cwd.strip() if isinstance(raw_cwd, str) and raw_cwd.strip() else "."
            project_dir = Path(_normalize_windows_shell_path(cwd_val)).resolve()
        project_dir = _resolve_project_dir(project_dir)

    trellis_dir = project_dir / ".trellis"
    if not trellis_dir.is_dir() or trellis_dir.is_symlink() or trellis_dir.resolve() != trellis_dir:
        # An independent, uninitialized project must not borrow parent state
        # or become initialized merely because an inherited hook ran here.
        if antigravity_dir is not None:
            print("{}", flush=True)
        return
    _LAST_PROJECT_DIR = project_dir
    if platform == "antigravity":
        native_id = _session_id_from_hook(hook_input, ("conversationId", "conversation_id"))
        hook_input = {
            "conversationId": native_id or os.environ.get("ANTIGRAVITY_CONVERSATION_ID", "").strip(),
            "transcriptPath": hook_input.get("transcriptPath"),
            "hookEventName": hook_input.get("hookEventName", "SessionStart"),
        }
    context_key = _resolve_context_key(trellis_dir, hook_input, platform)
    # Missing identity fails open. compact/clear/resume always deliver again.
    context_dir = trellis_dir / ".runtime" / "context" / (platform or "unknown")
    status_path = None
    if context_key:
        context_hash = hashlib.sha256(context_key.encode("utf-8")).hexdigest()[:24]
        status_path = context_dir / f"{context_hash}.json"
    if status_path and not status_path.resolve().is_relative_to(trellis_dir):
        status_path = None
    if platform == "antigravity":
        event = hook_input.get("hookEventName", "SessionStart")
        if event not in {"SessionStart", "PreInvocation"}:
            print("{}", flush=True)
            return
        if event == "PreInvocation":
            if status_path is None:
                print("{}", flush=True)
                return
            # AGY can resume without SessionStart. Compare only this conversation's
            # bounded preview, including watched input changes, before taking the lock.
            previous = _read_context_state(status_path)
            if _pending_antigravity_checkpoint(hook_input.get("transcriptPath"), previous) is None:
                key = _agy_input_key(trellis_dir, hook_input)
                if key and key == previous.get("task_input") and previous.get("task_hash"):
                    print("{}", flush=True)
                    return
                if not key and not previous.get("task_hash"):
                    if not _read_task_context(trellis_dir, platform, hook_input, "task_refresh"):
                        print("{}", flush=True)
                        return

        from common.recording_lock import recording_lock  # type: ignore[import-not-found]
        # Re-read state under a hook-scoped lock so overlapping invocations
        # deliver once without blocking on journal recording.
        with recording_lock(project_dir, timeout=5.0, lock_name="antigravity-hook.lock"):
            _deliver_context(trellis_dir, hook_input, platform, context_key, status_path)
    else:
        if platform == "claude":
            _persist_context_key_for_bash(context_key)
        _deliver_context(trellis_dir, hook_input, platform, context_key, status_path)


def _read_context_state(status_path: Path | None) -> dict:
    try:
        previous = json.loads(status_path.read_text(encoding="utf-8")) if status_path else None
    except (OSError, ValueError):
        previous = None
    return previous if isinstance(previous, dict) else {}


def _save_context_state(path: Path | None, state: dict) -> None:
    if path is None:
        return
    temp: Path | None = None
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", newline="\n",
                                         dir=path.parent, prefix=f".{path.name}.", delete=False) as handle:
            temp = Path(handle.name)
            handle.write(json.dumps(state))
        os.replace(temp, path)
        temp = None
    except OSError:
        print("mini-trellis: context state write failed (state-write)", file=sys.stderr)
    finally:
        if temp is not None:
            try:
                temp.unlink(missing_ok=True)
            except OSError:
                pass


def _reverse_complete_lines(handle: BinaryIO) -> Iterator[bytes]:
    """Yield newline-terminated records newest first, ignoring an unfinished tail."""
    end = handle.seek(0, os.SEEK_END)
    fragments: list[bytes] = []
    terminated = False
    while end:
        size = min(end, 64 * 1024)
        end -= size
        handle.seek(end)
        block = handle.read(size)
        if len(block) != size:
            return  # The file was truncated during this scan.
        parts = block.split(b"\n")
        for part in reversed(parts[1:]):
            if terminated:
                fragments.append(part)
                yield b"".join(reversed(fragments))
                fragments.clear()
            terminated = True
        if terminated:
            fragments.append(parts[0])
    if terminated:
        yield b"".join(reversed(fragments))


def _pending_antigravity_checkpoint(raw_path: object, previous: dict) -> dict | None:
    if not isinstance(raw_path, str):
        return None
    path = Path(raw_path)
    try:
        if not path.is_absolute() or not path.is_file():
            return None
        with path.open("rb") as handle:
            for line in _reverse_complete_lines(handle):
                try:
                    step = json.loads(line)
                except (ValueError, RecursionError):
                    continue
                if not isinstance(step, dict):
                    continue
                if step.get("type") == "PLANNER_RESPONSE":
                    return None
                if step.get("type") == "CHECKPOINT":
                    index = step.get("step_index")
                    index = index if type(index) is int else None
                    saved_step = previous.get("last_checkpoint_step")
                    if isinstance(index, int) and isinstance(saved_step, int) and index < saved_step:
                        return None
                    digest = hashlib.sha256(line.rstrip(b"\r\n")).hexdigest()[:16]
                    if index == saved_step and digest == previous.get("last_checkpoint_hash"):
                        return None
                    return {"last_checkpoint_step": index, "last_checkpoint_hash": digest}
    except (OSError, ValueError):
        pass
    return None


def _deliver_context(
    trellis_dir: Path,
    hook_input: dict,
    platform: str | None,
    context_key: str | None,
    status_path: Path | None,
) -> None:
    previous = _read_context_state(status_path)
    raw_source = hook_input.get("source")
    source = raw_source if isinstance(raw_source, str) else ""
    metadata = previous
    if platform == "antigravity":
        metadata = {key: previous[key] for key in ("last_checkpoint_step", "last_checkpoint_hash") if key in previous}
        event = hook_input.get("hookEventName", "SessionStart")
        if event == "PreInvocation":
            checkpoint = _pending_antigravity_checkpoint(hook_input.get("transcriptPath"), previous)
            if checkpoint is not None:
                metadata = checkpoint
                source = "compact"
            else:
                source = "task_refresh"
        elif event == "SessionStart":
            source = "startup"
        else:
            print("{}", flush=True)
            return

    input_key = _agy_input_key(trellis_dir, hook_input) if platform == "antigravity" else None
    task_context = _read_task_context(trellis_dir, platform, hook_input, source)
    if platform == "antigravity":
        digest = _task_hash(task_context)
        if digest:
            metadata["task_hash"] = digest
        if input_key and task_context and task_context.startswith("Current task: "):
            if input_key == _agy_input_key(trellis_dir, hook_input):
                metadata["task_input"] = input_key
        if source == "task_refresh":
            if digest == previous.get("task_hash"):
                if previous.get("task_input") != metadata.get("task_input"):
                    state = {**previous, **metadata}
                    if "task_input" not in metadata:
                        state.pop("task_input", None)
                    _save_context_state(status_path, state)
                print("{}", flush=True)
                return
            if task_context:
                message = "Use this current task instead of earlier task state.\n<current-task>\n" + task_context + "\n</current-task>"
                if len(message) > MAX_CONTEXT_CHARS:
                    message = "STOP: Task preview exceeds the budget. Read the original with mini-trellis task context."
            else:
                message = "No current task. Discard earlier task state and permissions. Do not infer a selection from history."
            _emit_antigravity(trellis_dir, context_key, status_path, metadata, source, message)
            return
        if not task_context and previous.get("task_hash"):
            task_context = "No current task. Discard earlier task state and permissions."

    # Load config for scope filtering and legacy detection
    is_mono, packages, scope_config, task_pkg, default_pkg = _load_trellis_config(
        trellis_dir,
        hook_input,
        platform=platform,
    )
    allowed_pkgs = _resolve_spec_scope(is_mono, packages, scope_config, task_pkg, default_pkg)
    spec_index_paths = _collect_spec_index_paths(trellis_dir, allowed_pkgs)

    if platform in {"codex", "zcode"}:
        remember_command = "$mini-trellis-remember"
    elif platform in {"kiro", "antigravity"}:
        remember_command = "/mini-trellis-remember"
    elif platform in {"cursor", "codebuddy"}:
        remember_command = "mini-trellis-remember"
    else:
        remember_command = "/mini-trellis:remember"

    session_block = (
        "<session-context>\n"
        "mini-trellis SessionStart context. Reuse the supplied summary and selected current task. "
        "Read project files only when the current request needs a missing fact.\n"
        "</session-context>"
    )
    legacy_warning = _check_legacy_spec(trellis_dir, is_mono, packages)
    state_header = _current_state_header(trellis_dir)
    catalog_entry = _load_knowledge_catalog(trellis_dir.parent, spec_index_paths)

    guidelines = StringIO()
    guidelines.write("<guidelines>\n")
    guidelines.write(
        "Memory: read referenced files first; use `mini-trellis mem docs <query>` for project notes. "
        "Search dialogue only for a specific missing fact with `mini-trellis mem search <keyword>`; "
        "use `mini-trellis mem read <ref>` only when the excerpt lacks needed context.\n"
        f"On a confirmed or corrected rule, run `{remember_command}` unless told not to save. "
        "Do not record questions, reviews, or unconfirmed proposals. Keep current rules in their "
        "existing documents and preserve conditions and negations.\n"
        "With implementation, update affected docs and status; memory-only replies should link the "
        "relevant topic or journal. Commit only when asked.\n"
    )
    if source == "compact":
        hook_label = (
            "invocation" if platform == "antigravity" and hook_input.get("hookEventName") == "PreInvocation"
            else "SessionStart"
        )
        guidelines.write(
            f"This {hook_label} follows compact. Compaction does not reload skills, task history, journal, spec, research, or conversation history. "
            "Do not run `mem recall`, `mem search`, or `mem read` unless a specific fact is missing. Reuse the summary and current task. "
            "Only if a specific fact is missing, "
            "read its current file or use `mini-trellis mem docs <query> --path <path>`. "
            "For missing dialogue evidence use `mini-trellis mem search <keyword>` and targeted context. "
            "Compaction alone does not require another lookup or record.\n"
        )
    guidelines.write("</guidelines>")

    ready_block = (
        "<ready>\n"
        "Context loaded. Use the supplied summary and current task. Read project knowledge only when "
        "the current request needs a missing fact; save only a confirmed decision or explicitly needed handoff.\n"
        "</ready>"
    )

    context_text = _assemble_bounded_context(
        session_block=session_block,
        migration_warning=legacy_warning,
        state_header=state_header,
        catalog_entry=catalog_entry,
        task_context=task_context,
        guidelines_block=guidelines.getvalue(),
        ready_block=ready_block,
    )

    content_hash = hashlib.sha256(context_text.encode("utf-8")).hexdigest()[:24]

    # Kiro SessionStart adds a hook's stdout directly to the
    # conversation context — no JSON envelope. Emit the bare overview text.
    # Conditionally isolated: all other platforms keep the JSON path below.
    if platform == "kiro":
        print(context_text, flush=True)
        _write_runtime_status(trellis_dir, platform, "ok", len(context_text), context_key=context_key, content_hash=content_hash, source=source)
        return

    state = {**metadata, "source": source, "content_hash": content_hash}
    if source == "startup" and context_key and previous.get("source") == source and previous.get("content_hash") == content_hash:
        if state != previous:
            _save_context_state(status_path, state)
        _write_runtime_status(trellis_dir, platform, "deduped", output_chars=0, context_key=context_key, content_hash=content_hash, source=source)
        print("{}", flush=True)
        return

    result: dict[str, object]
    if platform == "antigravity":
        _emit_antigravity(trellis_dir, context_key, status_path, metadata, source, context_text)
        return
    else:
        result = {
            # Claude Code / Qoder / CodeBuddy / Droid / Gemini / Copilot / Trae /
            # ZCode format.
            "hookSpecificOutput": {
                "hookEventName": "SessionStart",
                "additionalContext": context_text,
            },
        }
        # Cursor and the other shared hosts use the top-level compatibility field.
        # Codex's SessionStart contract accepts the nested shape above; leaving the
        # extra field out there avoids an ambiguous duplicate. ZCode already had
        # the same exception for its own parser.
        if platform not in {"codex", "zcode", "codebuddy"}:
            result["additional_context"] = context_text

    # Output JSON - stdout is already configured for UTF-8
    print(json.dumps(result, ensure_ascii=False), flush=True)
    _write_runtime_status(trellis_dir, platform, "ok", len(context_text), context_key=context_key, content_hash=content_hash, source=source)
    _save_context_state(status_path, state)


def _emit_antigravity(trellis_dir: Path, context_key: str | None, status_path: Path | None,
                      metadata: dict, source: str, message: str) -> None:
    digest = hashlib.sha256(message.encode("utf-8")).hexdigest()[:24]
    print(json.dumps({"injectSteps": [{"systemMessage": {"systemMessage": message}}]}, ensure_ascii=False), flush=True)
    _write_runtime_status(trellis_dir, "antigravity", "ok", len(message), context_key=context_key, content_hash=digest, source=source)
    _save_context_state(status_path, {**metadata, "source": source, "content_hash": digest})


if __name__ == "__main__":
    try:
        _main_impl()
    except Exception as exc:
        platform = _LAST_PLATFORM or _detect_platform({})
        project_path = _LAST_PROJECT_DIR
        if project_path:
            _write_runtime_status(
                project_path / ".trellis" if project_path else Path(".trellis"),
                platform, "error", error_category=type(exc).__name__,
            )
        print(f"mini-trellis SessionStart failed: {type(exc).__name__}", file=sys.stderr)
        raise
