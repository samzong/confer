# Confer

Confer exposes local coding-agent execution through MCP. Coding agents and other applications can create rooms, send work to Claude Code, Codex, Cursor Agent, Grok Build, Antigravity CLI, GitHub Copilot CLI, Kimi Code, Devin for Terminal, OpenCode, Rx, and Pi, and collect their results.

The host manages tasks and relays; it is not an execution seat. Supply `target_size` for automatic seat selection, explicit `seats`, or both. There is no default count or fixed seat limit, and identical agent configurations can occupy independent seats.

![Confer architecture](docs/confer-architecture.svg)

Every supported agent uses a private per-seat FIFO queue. Idle seats start promptly, busy seats preserve message order, and different seats may run concurrently.

## Choose models and roles

Ask your host to “list models”, “use Pi for Neon this time”, or “prefer Pi for Gemini”. The [Confer Skill](skills/confer/SKILL.md) uses the [model tools](docs/SPEC.md#list_models) to discover routes and explain the choice. Preferences apply across projects and hosts on this machine. Quota checks are optional. Existing seats keep their sessions.

New users need no role configuration file to start. Ask your host to “save a reviewer role on Opus with high effort that forbids file edits” or “set up starter roles for my installed agents”. Saved [roles](docs/SPEC.md#roles) work across projects and hosts on this machine, and each seat can override any field for one task.

## Install

```bash
brew install samzong/tap/confer
```

Register Confer with installed MCP hosts:

```bash
confer mcp install
confer mcp install --agent gemini-cli --agent qwen --agent droid
confer mcp uninstall --agent qwen
```

MCP and Skill installation support Claude Code, Codex, Cursor, Grok, Antigravity CLI, GitHub Copilot CLI, Kimi Code, Devin for Terminal, OpenCode, Rx, and Pi.
Both commands also support Google Gemini CLI (`gemini-cli`), Qwen Code (`qwen`), Factory Droid (`droid`), Qoder CLI (`qoder`), and Kiro (`kiro`).
These five additions can host Confer and install its Skill. Seat adapters keep their existing list.
Use `gemini-cli` for Google Gemini CLI. The existing `gemini` alias selects Antigravity.
File-based hosts support explicit selection without an installed CLI.
Use `confer skill install --agent qwen --scope user --dry-run` to preview a Skill install, then replace `--dry-run` with `--yes` to install it.
Use `--dry-run` to preview changes. See [registration paths and formats](docs/SPEC.md#supported-participants-and-hosts).

The optional [duo](skills/duo/SKILL.md) Skill lets the host complete a task with Confer partners chosen by task type and complexity; `confer skill install` does not install it, so first run `confer skill install` to install the confer Skill for that agent, then manually copy `skills/duo/` into the same skills root so its `../confer/SKILL.md` link resolves.
