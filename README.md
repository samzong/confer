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

The optional [Duo](skills/duo/SKILL.md) skill is the collaboration contract for Lody and Confer. `confer skill install` does not install Duo. It embeds only the Confer skill.

Clone this repository and keep `bin/lody-shim`, `devenv/`, and `skills/duo/` together. That directory is the Duo checkout. Run `confer skill install` first. Then link Duo next to the installed Confer skill:

```bash
ln -s <checkout>/skills/duo <skills-root>/duo
```

The link must sit next to `confer/` so `../confer/SKILL.md` resolves. The scripts find `devenv/` from that checkout. A copy that leaves the checkout does not run the shim or the board.

Install the `gmc` and `pre-ship` programs from their own repositories. Install the `land` and `liability-review` skills from [samzong/samzong](https://github.com/samzong/samzong). This repository does not include those skills.

In Lody, open Settings and then Agent Roles. Create Builder, Reviewer, Fast, and Head from `skills/duo/references/agent-roles.md`. Bind a model to each role on that screen.
