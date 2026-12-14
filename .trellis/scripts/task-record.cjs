/* global require, module, process, TextDecoder */
/* eslint-disable @typescript-eslint/no-require-imports -- Installed in projects with either ESM or CommonJS. */
/* Shared by the CLI and JavaScript hosts. Markdown is the only task state. */
const fs = require("node:fs");
const path = require("node:path");
const { createHash } = require("node:crypto");
const MARKER = "<!-- mini-trellis-task:1 -->";
const HISTORY = "\n## History\n";
const statuses = ["pending", "in_progress", "completed", "failed", "paused"];

function text(value) {
  return typeof value === "string" && value.trim().length > 0;
}

function validate(task) {
  if (
    !task ||
    task.version !== 1 ||
    !/^[a-z0-9][a-z0-9-]*$/.test(task.id || "") ||
    !["active", "paused", "completed"].includes(task.status) ||
    !["inspect_only", "implement"].includes(task.permission) ||
    !["title", "goal", "scope", "createdAt", "updatedAt"].every((key) =>
      text(task[key]),
    ) ||
    !["references", "completion"].every(
      (key) =>
        Array.isArray(task[key]) &&
        task[key].length > 0 &&
        task[key].every(text),
    ) ||
    !Array.isArray(task.steps) ||
    !task.steps.length ||
    !task.steps.every(
      (step) =>
        step &&
        text(step.title) &&
        text(step.check) &&
        statuses.includes(step.status) &&
        typeof step.result === "string" &&
        (step.status !== "completed" || text(step.result)),
    ) ||
    task.steps.filter((step) => step.status === "in_progress").length > 1 ||
    (task.status === "completed" &&
      task.steps.some((step) => step.status !== "completed"))
  ) {
    throw new Error("Invalid task state. Fix the task file before continuing.");
  }
  let watched = 0;
  task.steps.forEach((step, i) => {
    const deps = step.depends ?? [];
    const files = step.watch ?? [];
    if (
      !Array.isArray(deps) ||
      deps.length !== new Set(deps).size ||
      deps.some((n) => !Number.isSafeInteger(n) || n < 1 || n > i)
    )
      throw new Error("Dependencies must be unique earlier step numbers.");
    if (
      !Array.isArray(files) ||
      files.length !== new Set(files).size ||
      files.some(
        (name) =>
          !text(name) ||
          /[\\:\p{Cc}]/u.test(name) ||
          name
            .split("/")
            .some(
              (part) =>
                !part ||
                part === "." ||
                part === ".." ||
                part.toLowerCase() === ".git",
            ) ||
          /^\.trellis\/(?:\.runtime|tasks)\//i.test(name),
      ) ||
      (step.digest !== undefined &&
        (!files.length || !/^[a-f0-9]{64}$/.test(step.digest)))
    )
      throw new Error(
        "Invalid watched file or digest. Use project-relative paths with /.",
      );
    watched += files.length;
  });
  if (watched > 32) throw new Error("Watch up to 32 files per task.");
  return task;
}

function quote(value) {
  return String(value)
    .split("\n")
    .map((line) => "> " + line)
    .join("\n");
}
function section(name, value) {
  return `\n## ${name}\n\n${quote(value)}\n`;
}

function renderTask(task) {
  validate(task);
  let result = `${MARKER}\n\n# Task\n\n- ID: ${task.id}\n- Status: ${task.status}\n- Permission: ${task.permission}\n- Created: ${task.createdAt}\n- Updated: ${task.updatedAt}\n`;
  for (const [name, value] of [
    ["Title", task.title],
    ["Goal", task.goal],
    ["Scope", task.scope],
    ["References", task.references.join("\n")],
    ["Completion", task.completion.join("\n")],
  ]) {
    result += section(name, value);
  }
  result += "\n## Steps\n";
  task.steps.forEach((step, index) => {
    result += `\n### ${index + 1}\n\n- Status: ${step.status}\n`;
    if (step.depends?.length)
      result += `- Depends on: ${step.depends.join(",")}\n`;
    if (step.watch?.length)
      result += `- Watch: ${JSON.stringify(step.watch)}\n`;
    if (step.digest) result += `- Digest: ${step.digest}\n`;
    for (const [name, value] of [
      ["Title", step.title],
      ["Check", step.check],
      ["Result", step.result],
    ]) {
      result += `\n#### ${name}\n\n${quote(value)}\n`;
    }
  });
  return result + HISTORY + (task.history || "");
}

function parseTask(input) {
  const normalized = input.replace(/\r\n/g, "\n");
  const boundary = normalized.indexOf(HISTORY);
  if (boundary < 0) throw new Error("Missing task History section.");
  const body = normalized.slice(0, boundary);
  if (!body.startsWith(MARKER + "\n"))
    throw new Error("Unsupported task format.");
  const sections = body.split("\n## ");
  const header = sections.shift();
  if (
    !/^<!-- mini-trellis-task:1 -->\n\n# Task\n\n(?:- (?:ID|Status|Permission|Created|Updated): [^\n]+\n?){5}$/.test(
      header,
    )
  ) {
    throw new Error("Unexpected task header. Preserve the task fields.");
  }
  const field = (source, name) => {
    const matches = [
      ...source.matchAll(new RegExp("^- " + name + ": (.+)$", "gm")),
    ];
    if (matches.length !== 1)
      throw new Error("Missing or duplicate field: " + name);
    return matches[0][1];
  };
  const unquote = (source) => {
    const lines = source.trimEnd().replace(/^\n+/, "").split("\n");
    if (lines.some((line) => line !== ">" && !line.startsWith("> ")))
      throw new Error("Task text must use Markdown blockquotes.");
    return lines.map((line) => (line === ">" ? "" : line.slice(2))).join("\n");
  };
  const named = (chunks, expected) => {
    const values = {};
    for (const chunk of chunks) {
      const end = chunk.indexOf("\n");
      const name = chunk.slice(0, end);
      if (!expected.includes(name) || name in values)
        throw new Error("Unexpected or duplicate section: " + name);
      values[name] = chunk.slice(end + 1);
    }
    if (Object.keys(values).length !== expected.length)
      throw new Error("Missing task sections.");
    return values;
  };
  const parts = named(sections, [
    "Title",
    "Goal",
    "Scope",
    "References",
    "Completion",
    "Steps",
  ]);
  if (parts.Steps.split("\n### ")[0].trim())
    throw new Error("Unexpected text before task steps.");
  const task = {
    version: 1,
    id: field(header, "ID"),
    status: field(header, "Status"),
    permission: field(header, "Permission"),
    createdAt: field(header, "Created"),
    updatedAt: field(header, "Updated"),
    title: unquote(parts.Title),
    goal: unquote(parts.Goal),
    scope: unquote(parts.Scope),
    references: unquote(parts.References).split("\n"),
    completion: unquote(parts.Completion).split("\n"),
    history: normalized.slice(boundary + HISTORY.length),
    steps: parts.Steps.split("\n### ")
      .slice(1)
      .map((source, index) => {
        const chunks = source.split("\n#### ");
        const first = chunks.shift();
        if (first.split("\n")[0] !== String(index + 1))
          throw new Error("Step numbers must be consecutive.");
        if (
          !/^\d+\n\n- Status: [^\n]+(?:\n- Depends on: \d+(?:,\d+)*)?(?:\n- Watch: \[[^\n]*\])?(?:\n- Digest: [a-f0-9]{64})?\n?$/.test(
            first,
          )
        )
          throw new Error("Unexpected step fields.");
        const fields = named(chunks, ["Title", "Check", "Result"]);
        return {
          status: field(first, "Status"),
          ...(first.includes("\n- Depends on: ")
            ? { depends: field(first, "Depends on").split(",").map(Number) }
            : {}),
          ...(first.includes("\n- Watch: ")
            ? { watch: JSON.parse(field(first, "Watch")) }
            : {}),
          ...(first.includes("\n- Digest: ")
            ? { digest: field(first, "Digest") }
            : {}),
          title: unquote(fields.Title),
          check: unquote(fields.Check),
          result: unquote(fields.Result),
        };
      }),
  };
  return validate(task);
}

function safePath(root, relative) {
  let current = path.resolve(root);
  for (const segment of relative.split("/")) {
    if (!segment || segment === "." || segment === "..")
      throw new Error("Invalid task path.");
    current = path.join(current, segment);
    try {
      if (fs.lstatSync(current).isSymbolicLink())
        throw new Error("Task paths must not be symbolic links.");
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
    }
  }
  return current;
}

function readTask(root, id) {
  if (!/^[a-z0-9][a-z0-9-]*$/.test(id)) throw new Error("Invalid task ID.");
  const file = safePath(root, `.trellis/tasks/${id}.md`);
  if (!fs.lstatSync(file).isFile())
    throw new Error("Expected a regular task file.");
  const data = fs.readFileSync(file);
  const task = parseTask(
    new TextDecoder("utf-8", { fatal: true }).decode(data),
  );
  if (task.id !== id) throw new Error("Task ID differs from its filename.");
  return { task, data };
}

function compact(value, size) {
  const line = String(value).replace(/\s+/g, " ").trim();
  return line.length <= size ? line : line.slice(0, size - 1) + "…";
}

// Hash only explicitly declared regular files. A missing input invalidates the
// check, but cannot prevent read-only recovery of the rest of the task.
function digestInputs(root, files) {
  const hash = createHash("sha256");
  for (const name of files) {
    const file = safePath(root, name);
    const stat = fs.lstatSync(file);
    if (!stat.isFile() || stat.size > 4 * 1024 * 1024)
      throw new Error("Expected a regular file up to 4 MiB: " + name);
    hash
      .update(name)
      .update("\0")
      .update(createHash("sha256").update(fs.readFileSync(file)).digest());
  }
  return hash.digest("hex");
}

// Edges point backwards. One forward pass covers transitive invalidations.
function reviewSteps(task, root) {
  const valid = new Set();
  const stale = [],
    blocked = [],
    failed = [],
    paused = [],
    ready = [];
  let running;
  task.steps.forEach((step, i) => {
    const n = i + 1;
    const waiting = step.depends?.some((dep) => !valid.has(dep));
    if (step.status === "paused") paused.push(n);
    if (step.status === "failed") failed.push(n);
    if (waiting) blocked.push(n);
    if (step.status === "completed") {
      let changed = false;
      if (step.watch?.length && task.status !== "completed") {
        try {
          changed =
            !root ||
            !step.digest ||
            digestInputs(root, step.watch) !== step.digest;
        } catch {
          changed = true;
        }
      }
      if (!changed && !waiting) {
        valid.add(n);
        return;
      }
      stale.push(n);
    } else if (step.status === "in_progress") {
      if (!waiting) running = n;
      else stale.push(n);
    }
    if (!waiting && step.status !== "paused" && step.status !== "in_progress")
      ready.push(n);
  });
  if (running) ready.unshift(running);
  return { stale, blocked, failed, paused, ready, passed: valid.size };
}

function formatContext(task, root) {
  const mode = process.env.MINI_TRELLIS_PROMPT || "standard";
  const configured = Number(process.env.MINI_TRELLIS_TASK_BUDGET);
  const budget =
    Number.isInteger(configured) && configured >= 450
      ? Math.min(1600, configured)
      : mode === "compact"
        ? 600
        : 850;
  const { stale, blocked, failed, paused, ready, passed } = reviewSteps(
    task,
    root,
  );
  const [current, next] = ready;
  const step = task.steps[current - 1];
  const closing =
    task.status === "active" && passed + (step ? 1 : 0) === task.steps.length;
  const file = `.trellis/tasks/${task.id}.md`;
  const permission =
    task.permission === "implement" ? "allowed" : "inspection only";
  const pauseNotice =
    task.status === "paused"
      ? 'STOP: task paused. "Continue" or "继续之前的任务" alone means status only. Report the pause in plain text. Wait for explicit permission to resume.'
      : "";
  const lines = [
    `Current task: ${compact(task.title, 120)} (${file})`,
    `Status: ${task.status}; implementation: ${permission}.`,
  ];
  if (pauseNotice) lines.push(pauseNotice);
  if (paused.length)
    lines.push(
      `Some steps are paused (${paused.join(", ")}).` +
        (task.status === "active"
          ? " Only independent steps may proceed."
          : ""),
    );
  if (blocked.length)
    lines.push(
      `Blocked steps: #${blocked.join(", #")} (waiting on prerequisites).`,
    );
  if (stale.length)
    lines.push(
      `Recheck steps: #${stale.join(", #")} (inputs or prerequisites changed).`,
    );
  if (failed.length) lines.push("Failed steps: " + failed.join(", "));
  lines.push("Goal: " + task.goal, "Scope: " + task.scope);
  if (step) {
    lines.push(
      `Current step: ${current}. ${step.title}`,
      "Step status: " + (stale.includes(current) ? "recheck" : step.status),
      "Check: " + step.check,
    );
  } else if (closing)
    lines.push(
      "Final verification: confirm all completion conditions before task complete.",
    );
  else
    lines.push(
      "Current step: no runnable step. Check pauses and dependencies.",
    );
  if (lines.join("\n").length > budget)
    return `${pauseNotice || "STOP:"} Implementation: ${permission}. Constraints exceed the preview budget. Read ${file} before continuing.`;
  let remaining = budget - lines.join("\n").length;
  function add(value) {
    if (value.length + 1 > remaining) return false;
    remaining -= value.length + 1;
    lines.push(value);
    return true;
  }
  if (closing) {
    const conditions = "Completion:\n- " + task.completion.join("\n- ");
    if (conditions.length > 172 || !add(conditions))
      add("Completion: Read all conditions in the original task.");
  }
  if (step?.result && !stale.includes(current))
    add("Last result: " + compact(step.result, 140));
  if (task.status === "paused") add("No steps can proceed while paused.");
  else if (next)
    add(`Next step: ${next}. ${compact(task.steps[next - 1].title, 100)}`);
  else if (step) add("Next step: none");
  if (mode === "enhanced")
    add(
      "Check the current tool list before relying on earlier restrictions. If a shell is available, use task <command> --help for uncertain flags. Only record verified results for in_progress steps.",
    );
  if (mode !== "compact")
    add(
      "If the requested result is here, report it now without running commands. Ignore past tool access. Only tools listed this turn are available. No tools listed means plain text only. State what remains unverified. Never write tool calls as text.",
    );
  add("References: " + compact(task.references.join("; "), 200));
  if (mode !== "compact")
    add("Keep unadopted ideas in the summary. Skip task history.");
  return lines.join("\n");
}

function startupContext(root, id) {
  try {
    // Hosts without a native session key can opt in with an explicit checkout-local path.
    if (!id) {
      const file = process.env.MINI_TRELLIS_TASK_FILE;
      if (
        !file ||
        !path.isAbsolute(file) ||
        path.dirname(path.resolve(file)) !==
          path.resolve(root, ".trellis/tasks") ||
        !file.endsWith(".md")
      )
        return "";
      id = path.basename(file, ".md");
    }
    const { task } = readTask(root, id);
    return task.status === "completed" ? "" : formatContext(task, root);
  } catch (error) {
    return (
      `Task recovery failed: .trellis/tasks/${id}.md: ` +
      compact(error.message, 180) +
      " Stop affected work; do not recover permissions from history."
    );
  }
}

module.exports = {
  MARKER,
  parseTask,
  renderTask,
  validate,
  safePath,
  readTask,
  formatContext,
  reviewSteps,
  digestInputs,
  startupContext,
};

// Python hosts resolve the session first and pass only a validated ID.
if (require.main === module)
  process.stdout.write(
    startupContext(process.argv[2] || process.cwd(), process.argv[3]),
  );
