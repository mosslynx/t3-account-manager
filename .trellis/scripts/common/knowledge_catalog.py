"""Render the same bounded project knowledge entry for shell and JS hosts."""
from __future__ import annotations

import re
import sys
from pathlib import Path

INDEX = ".trellis/index.md"
MAX_CHARS = 1200
SKIP_DIRS = {"node_modules", "vendor", "dist", "build", "coverage", "out", "venv", "__pycache__"}


def _valid_target(root: Path, target: str) -> bool:
    path = Path(target)
    if path.is_absolute() or path.drive or ".." in path.parts or path.suffix.lower() not in {".md", ".mdx"}:
        return False
    try:
        real = (root / path).resolve(strict=True)
        if real.suffix.lower() not in {".md", ".mdx"} or not real.is_file():
            return False
        # Check both names: links and Windows junctions must not bypass eligibility.
        for parts in (path.parts, real.relative_to(root).parts):
            trellis = len(parts) > 2 and parts[0].lower() == ".trellis" and parts[1].lower() in {"spec", "research"}
            if any(name.lower() in SKIP_DIRS or (name.startswith(".") and not (trellis and i == 0))
                   for i, name in enumerate(parts[:-1])):
                return False
            if trellis:
                continue
            eligible = False
            # Explicit navigation may point into a child checkout or workspace package.
            for i, name in enumerate(parts):
                lower = name.lower()
                if lower in {"doc", "docs"} or (i == len(parts) - 1 and lower.startswith("readme")):
                    owner = root.joinpath(*parts[:i])
                    if owner == root or (owner / ".git").exists() or (owner / "package.json").is_file():
                        eligible = True
                        break
            if not eligible:
                return False
        return True
    except (OSError, RuntimeError, ValueError):
        return False


def _parse_entry(text: str) -> tuple[str, str]:
    link = re.fullmatch(r"\[([^\]]+)\]\((.+)\)", text)
    if link:
        reason, target = link.groups()
        if target.startswith("<") and target.endswith(">"):
            target = target[1:-1]
        return target, reason.strip()
    pair = re.fullmatch(r"`?(.+?\.mdx?)`?\s+[—-]\s+(.+)", text, re.IGNORECASE)
    return (pair[1], pair[2]) if pair else ("", "")


def knowledge_catalog(root: Path, spec_indexes: list[str]) -> str:
    root = root.resolve()
    index = root / INDEX
    rows: list[str] = []
    more = "More spec indexes: .trellis/spec/"
    notices: list[str] = []
    partial = False
    if index.exists() or index.is_symlink():
        try:
            resolved_index = index.resolve()
            if not resolved_index.is_relative_to(root) or not index.is_file():
                raise ValueError("invalid index")
            if resolved_index != index and not _valid_target(root, str(resolved_index.relative_to(root))):
                raise ValueError("invalid index target")
            # A malformed or accidentally pasted long document must not stall a hook.
            with index.open("rb") as src:
                raw = src.read(65537)
            partial = len(raw) > 65536
            if partial:
                raw = raw[:65536]
                # Drop at most 3 trailing bytes if a multi-byte UTF-8 char splits at byte 65536.
                content = ""
                for trim in range(4):
                    try:
                        content = (raw[:-trim] if trim else raw).decode("utf-8-sig")
                        break
                    except UnicodeDecodeError:
                        if trim == 3:
                            raise
                content = content.rpartition("\n")[0]
            else:
                content = raw.decode("utf-8-sig")
            invalid: list[int] = []
            for line_no, line in enumerate(content.splitlines(), 1):
                bullet = re.fullmatch(r"[-*+](?:\s+(.*))?", line.strip())
                if not bullet:
                    continue
                target, reason = _parse_entry(bullet[1] or "")
                if not reason or not _valid_target(root, target):
                    invalid.append(line_no)
                    continue
                rows.append(f"- {target} — {reason}")
            if invalid:
                noun = "entry" if len(invalid) == 1 else "entries"
                lines = ", ".join(str(n) for n in invalid[:3])
                if len(invalid) > 3:
                    lines += ", …"
                notices.append(f"Skipped {len(invalid)} invalid catalog {noun}. See {INDEX} (lines {lines}).")
            if rows or partial:
                more = f"More entries: open {INDEX}"
        except (OSError, RuntimeError, UnicodeError, ValueError):
            notices.append(f"Could not read {INDEX}.")
    if not rows:
        rows = [f"- {path}" for path in spec_indexes if _valid_target(root, path)]
    full = "\n".join(rows + notices)
    if not partial and len(full) <= MAX_CHARS:
        return full
    notices.append(more)
    used = len("\n".join(notices))
    visible: list[str] = []
    for row in rows:
        used += len(row) + 1
        if used > MAX_CHARS:
            break
        visible.append(row)
    return "\n".join(visible + notices)


if __name__ == "__main__":
    # Keep UTF-8 and LF identical when JS hosts read a Windows subprocess pipe.
    if hasattr(sys.stdin, "reconfigure"):
        sys.stdin.reconfigure(encoding="utf-8")  # type: ignore[union-attr]
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", newline="\n")  # type: ignore[union-attr]
    print(knowledge_catalog(Path.cwd(), sys.stdin.read().splitlines()))
