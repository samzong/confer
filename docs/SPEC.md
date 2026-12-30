# Confer Design

## Product definition

Confer is a local MCP server for running and resuming installed coding agents. A coding agent or another application can integrate through MCP and manage task decomposition, relays, and result acceptance. It is a standalone Rust binary and has no dependency on Recall, Orca, or a daemon.

![Confer architecture](confer-architecture.svg)

## Supported participants and hosts

The following products can act as external room participants and as MCP hosts:

| ID | Product | Participant command | MCP registration |
| --- | --- | --- | --- |
| `claude` | Claude Code | `claude` | native `claude mcp` command |
| `codex` | Codex | `codex exec` | native `codex mcp` command |
| `cursor` | Cursor Agent | `agent` or `cursor-agent` | `~/.cursor/mcp.json` |
| `grok` | Grok Build | `grok` | native `grok mcp` command |
| `agy` | Antigravity CLI (alias: `gemini`; Gemini models use this seat via the `model` field) | `agy` | native `agy mcp` command, or `~/.gemini/config/mcp_config.json` when `agy` is not on `PATH` |
| `copilot` | GitHub Copilot CLI | `copilot` | `$COPILOT_HOME/mcp-config.json` (default `~/.copilot/mcp-config.json`) |
| `kimi` | Kimi Code | `kimi` | `$KIMI_CODE_HOME/mcp.json` (default `~/.kimi-code/mcp.json`) |
| `devin` | Devin for Terminal | `devin` | `$XDG_CONFIG_HOME/devin/mcp_config.json` (default `~/.config/devin/mcp_config.json`) |
| `opencode` | OpenCode | `opencode` | `$XDG_CONFIG_HOME/opencode/opencode.json` (default `~/.config/opencode/opencode.json`) |
| `rx` | Rx | `rxa acp` | `$RX_HOME/mcp.json` (default `~/.rx/mcp.json`) |
| `pi` | Pi | `pi --mode rpc` | `$PI_CODING_AGENT_DIR/mcp.json` (default `~/.pi/agent/mcp.json`) |

MCP and Skill installation also support these hosts. They do not become seat adapters.
All MCP entries below use JSON with a top-level `mcpServers` object and a `command` string plus an `args` array.
Skill paths are roots containing `confer/SKILL.md`; Kitup selects an existing supported root before the first default root.

| Host ID | Product | User MCP configuration | User / project Skill roots | Official references |
| --- | --- | --- | --- | --- |
| `gemini-cli` | Google Gemini CLI | `$GEMINI_CLI_HOME/.gemini/settings.json` (default `~/.gemini/settings.json`) | `~/.gemini/skills` or `~/.agents/skills` / `.agents/skills` or `.gemini/skills` | [Configuration](https://geminicli.com/docs/reference/configuration/), [MCP](https://geminicli.com/docs/tools/mcp-server/), [Skills](https://geminicli.com/docs/cli/skills/) |
| `qwen` | Qwen Code | `$QWEN_HOME/settings.json` (default `~/.qwen/settings.json`) | `~/.qwen/skills` / `.qwen/skills` | [Configuration](https://qwenlm.github.io/qwen-code-docs/en/users/configuration/settings/), [MCP](https://github.com/QwenLM/qwen-code/blob/main/docs/developers/tools/mcp-server.md), [Skills](https://qwenlm.github.io/qwen-code-docs/en/users/features/skills/) |
| `droid` | Factory Droid | `~/.factory/mcp.json` | `~/.factory/skills` / `.factory/skills` | [MCP](https://github.com/Factory-AI/factory/blob/main/docs/cli/configuration/mcp.mdx), [Skills](https://github.com/Factory-AI/factory/blob/main/docs/cli/configuration/skills.mdx) |
| `qoder` | Qoder CLI | `$QODER_CONFIG_DIR/settings.json` (default `~/.qoder/settings.json`) | `~/.qoder/skills` / `.qoder/skills` | [Configuration](https://docs.qoder.com/cli/settings-reference), [MCP](https://docs.qoder.com/cli/mcp-reference), [Skills](https://docs.qoder.com/cli/Skills) |
| `kiro` | Kiro IDE and CLI | `~/.kiro/settings/mcp.json` | `~/.kiro/skills` / `.kiro/skills` | [MCP](https://kiro.dev/docs/mcp/configuration/), [Skills](https://kiro.dev/docs/skills/) |

`gemini-cli` selects Google Gemini CLI. The existing `gemini` alias still selects Antigravity (`agy`).
All five additional hosts include `type: "stdio"` in their MCP entries.
MCP installation expands a leading `~/` in directory overrides (`GEMINI_CLI_HOME`, `QWEN_HOME`, `QODER_CONFIG_DIR`, `KIMI_CODE_HOME`, `RX_HOME`, and `PI_CODING_AGENT_DIR`) and rejects relative paths.
Copilot requires an absolute path in `COPILOT_HOME`. Devin requires a nonempty absolute path in `XDG_CONFIG_HOME`.
For user Skill installation, `GEMINI_CLI_HOME`, `QWEN_HOME`, `QODER_CONFIG_DIR`, and `PI_CODING_AGENT_DIR` select the `skills` subdirectory through Kitup and accept relative paths inside `HOME`.
Kitup host specifications require user paths inside `HOME`. An override outside `HOME` fails before installation instead of writing to the default path.
Auto selection validates overrides only for detected hosts. An absent host with an external override does not block other installations.
Project Skill paths and explicitly selected unrelated hosts stay unchanged.
Kiro custom agents may need MCP configuration inclusion and Skill resource URIs enabled in their agent configuration. Installation does not change those settings.

Pi uses an in-process ACP bridge to its native RPC mode. MCP is the public protocol. Every seat uses an ACP v1 lifecycle internally. Cursor, Grok, Copilot, Kimi Code, OpenCode, and Rx use native ACP over stdio; Codex uses an in-process ACP bridge to its app-server; Claude, Antigravity, and Devin use in-process ACP bridges to their native headless commands. Confer ships one Rust binary and requires no separate bridge runtime.

## Room model

A room belongs to one normalized workspace supplied explicitly by the host task, never inferred from the MCP process working directory. The input must be an absolute path to an existing directory. Creation and current-workspace discovery normalize a Git directory to the canonical result of `git rev-parse --show-toplevel`. Different Git worktrees are different workspaces. Outside Git, the canonical supplied directory is the workspace.

The host verifies the returned root against its own task before using it for subsequent room calls. Existing-room operations canonicalize the supplied root and require it to match the stored room workspace; they do not rediscover a Git root or retarget the room. Symlink aliases of the same root are accepted. Workspace matching prevents accidental cross-project routing, not filesystem access by a malicious caller.

Workspace discovery and participant processes both ignore inherited `GIT_DIR` and `GIT_WORK_TREE`. All participant transports start in the verified room root; changing the MCP server's launch environment cannot redirect these Git location variables into a different project.

The host manages the work and is not an execution seat. In coding-agent workflows, the host acts as the management agent; applications may implement that role in code. At creation, `target_size` requests execution seats only. It must be positive when supplied. There is no default count or fixed seat limit: provide `target_size`, at least one explicit seat, or both. Creation uses the larger of `target_size` and the explicit seat count, and `add_seat` may grow the room later.

A seat has an independent ID, room address, and native session mapping. Agent, model, and reasoning effort are configuration fields, not a unique identity. Multiple seats may use identical configurations, and the number of seats is not limited by the number of installed agent types.

A room is a coordination context whose reuse is decided by the caller. Workspace matching does not imply automatic reuse. The bundled Skill guides coding-agent hosts to reuse a room from their current session context and to discover historical rooms only when the user asks to continue one; applications may supply their own workflow.

Rooms may add seats as new roles become useful and retire seats whose role is complete. Retiring a seat preserves its metadata and native session mapping but permanently removes it from direct, multicast, and broadcast addressing.

Each external seat has these optional selection fields:

```json
{
  "role": "reviewer",
  "agent": "codex",
  "model": "gpt-5.6-sol",
  "reasoning_effort": "high",
  "name": "planner",
  "instructions": "Design the change. Do not edit files."
}
```

`role` references a user-defined preset from `roles`. Confer expands a preset when it creates the seat and stores the resolved fields. Later changes to that role affect new seats only. `name` is a room address, not a built-in role. `instructions` are visible only to that seat. Every delivery includes those stable instructions and the current message, including when resuming a session whose first prompt failed. A recorded native session ID does not imply that instructions were delivered. Confer generates a unique seat name when none is supplied.

Rooms have no lifecycle status, automatic expiration, or garbage collection. A persisted room remains addressable by ID in its workspace. Starting a new room does not change or delete earlier rooms.

## Local state

Confer stores disposable room metadata and advisory seat lease files:

```text
$XDG_STATE_HOME/confer/rooms.json
$XDG_STATE_HOME/confer/rooms.json.lock
$XDG_STATE_HOME/confer/seat-locks/*.lock
$XDG_STATE_HOME/confer/runtime/<pid>-<suffix>/{lease,seats.json}
```

On macOS and Linux, `XDG_STATE_HOME` must be an absolute path. An unset, empty, or relative value falls back to `~/.local/state`. The legacy `~/.confer` directory is neither read nor migrated; existing files remain untouched. Restart all Confer MCP processes after upgrading. Native agent sessions remain in their original stores.

`rooms.json` contains a schema version and room records with:

- room ID, name, workspace root, and timestamps;
- originating host identity when known;
- external seat identity and selection fields;
- external seat active or retired status;
- native agent session ID and adapter recovery fields when a session has started.

These files do not contain message bodies, agent replies, queued messages, delivery status, full transcripts, tool calls, thinking, or code snapshots. A seat lease file holds the current delivery ID from the moment its worker takes the lease until that delivery returns; it contains no message content. Native agent stores remain the source of truth for conversation history.

At startup, Confer scans up to 128 entries in `runtime/`. It removes stale instance directories only if it can lock their leases. It stages a new directory, takes an exclusive `flock` on `lease`, and creates an empty `seats.json` snapshot. It then renames the directory to publish it. Confer holds the lock while it publishes running seats and removes the directory on normal exit. `confer status` probes leases and reads live snapshots without changing the files.

Room metadata writes use a short advisory lock and atomic replacement. Current writes use schema version 3; versions 1 and 2 remain readable and normalize on the next mutation, while unknown newer versions fail closed. Removing the disposable room cache resets Confer discovery without deleting native agent sessions.

## Readiness and selection

Readiness checks are local and run when a room is created, when a seat is added, and before each delivery starts. They inspect the executable and local authentication or configuration state without calling a model or checking quota. OpenCode requires only an executable because Zen free models can work without login; paid provider credentials and model availability are checked by OpenCode at delivery time. Rx requires `rxa` and an installed `rx-agent` binary. It also requires a ready launcher default provider. When the launcher default provider is unset or `none`, non-empty credentials in `$RX_HOME/auth.json` or a configured model with native provider credentials in the environment also satisfy readiness. Readiness inspects only provider names, model selection, and credential presence. Error formatting reads local Rx credential stores in memory only to redact leaked values from failed output. Confer never copies credentials or writes provider configuration. A positive result means `locally_ready`; it does not guarantee provider availability, model access, or remaining quota.

Pi requires the `pi` executable and a local configuration marker. Confer looks for `auth.json` or `models.json` in the Pi configuration directory. A nonempty `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, or `OPENROUTER_API_KEY` also qualifies. Pi checks access to the selected provider at delivery time.

For Pi, use the exact `provider/model` ID from `pi --list-models`, such as `google-ai-ultra/gemini-4-neon`. If the ID contains more than one slash, Confer checks the available provider and model pairs. Exactly one pair must match. Pi accepts `off`, `minimal`, `low`, `medium`, `high`, `xhigh`, or `max` as `reasoning_effort`, subject to model support. Confer sets the requested model and thinking level through RPC and reads both back before it sends the prompt. A mismatch stops delivery. Omit either field to use Pi's choice for that setting.

Creation and seat addition validate the final selected agent's deterministic configuration before saving any room change. Delivery uses the same validation. Malformed Cursor model options, conflicting option sources, and unsupported local effort values fail immediately. Model availability and provider-specific capabilities remain native runtime checks. Cursor accepts `reasoning_effort` without `model` and applies it to its configured default model; a default that does not support that effort returns a native error. Copilot applies `model` and then `reasoning_effort` through ACP session configuration options; a model or effort its session does not offer returns a native error. Kimi Code applies `model` and then `reasoning_effort` (`thinking`) through ACP session configuration options; a model or effort its session does not offer returns a native error. Rx applies `model` and then `reasoning_effort` (`thinking`) through ACP session configuration options. Model IDs use the native `provider/model` form. An unset model or effort uses the current Rx configuration. Unsupported values return a native error. OpenCode applies `mode=build`, then `model`, then `reasoning_effort` (`effort`) through ACP session configuration options. Effort values are the selected model's variants, such as `low`, `high`, `max`, or `default`, and pass through unchanged; a value the model does not offer returns a native error. Model IDs pass through unchanged. Devin applies `model` through `devin --model` and rejects `reasoning_effort` outright.

The host may specify all, some, or none of the seats. For unspecified agents and remaining target positions, Confer cycles through locally ready supported agents, placing agent types other than the known host first. Agent types may repeat; the host's agent type remains eligible. Explicit agent choices are honored. A seat that sets `model` or `reasoning_effort` must also set `agent`. Confer does not infer an agent from a model name. Creation and seat addition fail before changing room state.

If an explicitly requested agent is unavailable, creation or seat addition fails with the agent, seat, and readiness reason. The operation does not modify room state. Confer does not choose a replacement or discard the requested model and effort. The caller decides whether to submit a new request with another agent.

## Session lifecycle

`create_room` creates logical seats only. It performs no model call and does not start empty agent sessions.

The first queued message to an external seat creates its native session and records the native session ID. Every seat has one in-process FIFO worker. A sent message enters that worker, starts promptly when the seat is idle, and remains `queued` while an earlier delivery runs. Different seats may run concurrently. A cross-process file lease serializes workers from separate MCP processes, but FIFO ordering is guaranteed only within one live MCP process. Queue processing does not retry a native message after dispatch may have begun.

Delivery tracking, queued messages, and results live only in the MCP process and are lost when it exits. Native work can continue. Adapters save a native session ID as soon as they observe it, through the existing room cache. CLI adapters observe IDs in output. Devin observes its ID in the ATIF export. Replies remain outside Confer state.

A non-empty, unlocked seat lease marks `previous_delivery_uncertain: true`. Confer refuses sends to that seat. It checks again under the lease before dispatch, including for already queued messages. Refusals include `uncertain_delivery_id` and `resume_command`. The command is null for Cursor or an unknown session ID. For Rx, the command is `rxa --resume <session-id>` in the stored workspace. It opens the saved native session in the Rx REPL. Run it only after the seat has no queued or running deliveries. Rx keeps its own model and thinking defaults for this interactive entry.

Inspect native work, then call `clear_uncertain_delivery` with that ID. Clearing neither dispatches nor retries a message. A later explicit send resumes the recorded session or creates one if no ID exists. Confer never automatically redelivers uncertain work. Removing the room cache resets discovery without deleting native sessions.

## Message visibility

Each seat has a private native session, sees only addressed messages, and returns replies to the current host. Multicast and broadcast send independent copies to selected or all external seats; seats see neither the room transcript nor peer replies. Only the host can relay, so Confer never starts an unbounded agent-to-agent loop.

## MCP tools

Confer exposes three user-level model tools, one role preset tool, and eight room tools. Only room calls require the verified `workspace`, except `list_rooms` with `scope: all`. Update callers and the bundled Skill together, restart MCP connections, and refresh schemas after upgrading. `target_size` excludes the host. Creation requires a target size or explicit seats. Unavailable choices fail without replacement. The room cache format and existing room workspaces are unchanged.

Exported tool schemas keep native JSON array and object types for nested parameters. At runtime, `seats`, `seat`, `recipients`, and `delivery_ids` accept either native JSON values or equivalent JSON strings from untyped MCP callers. When those fields receive booleans, `null`, unexpected scalars, or disallowed empty arrays, Confer returns a circuit-breaker parameter error. The error names the tool, the field path, and the received value type, and warns against unchanged retries. It also gives a concrete fallback such as single-target calls, `add_seat` loops, or JSON string encoding.

By default, every MCP tool response stays within 8,800 UTF-8 bytes when serialized as JSON. Before measuring size, Confer strips ANSI escape sequences and normalizes bare carriage-return progress frames in rendered text and errors. In-memory `DeliveryState` values and persisted `rooms.json` records remain raw and lossless, and Confer never writes message or reply files. When a room response exceeds the inline budget, Confer keeps target, uncertain, and active seats first and sets `omitted_seats`. Oversized tool errors also fold from head and tail within the same byte limit.

### `list_models`

Use this tool without a workspace. It lists model names, families, routes and matching preferences. Use `query` for a whole name, a family, a short name or a version. Search results include matching variants and dated snapshots. Use `agent` to limit discovery to one agent or route. Identical names and versions share one entry. Native IDs retain each provider path. A floating alias does not prove a specific version.

Confer queries locally ready adapters in parallel. Each adapter supplies its own catalog format and optional quota data. The selection rules use the returned model identities and route IDs. Adding a model to a supported catalog requires no change to a name table.

| Source | Read operation |
| --- | --- |
| Antigravity, Cursor, Grok, OpenCode, Rx | Native `models` command |
| Pi | `pi --list-models` |
| Devin | `devin models list --format json --process-model in-process` |
| Codex | Visible slugs in `$CODEX_HOME/models_cache.json` or `~/.codex/models_cache.json` |
| Claude Code, Copilot | Alias examples in `claude --help` and model IDs in `copilot help config` |

The CLI commands run in the user home directory. Help and local caches can omit models or include models the user cannot access. Each catalog command has a 12-second timeout and an 8 MiB output limit. `unavailable_catalogs` identifies failed, empty or unsupported sources among locally ready agents. Kimi Code has no catalog adapter. Explicit seat configuration still works without a catalog. If a model tool reports `omitted`, use a narrower query or `full_output: true`.

For `list_models` and `resolve_model`, only `include_quota: true` requests quota data. Antigravity uses `agy usage --json` and matches models to groups. Codex uses the account limits from `account/rateLimits/read`. Disabled windows do not count. The lowest reported remaining fraction limits the route. For several exhausted windows, `reset_at` gives the latest reset if all reset times are known. A missing or failed probe gives `unknown`. A positive balance cannot guarantee completion. Confer does not persist balances or send test prompts.

### `resolve_model`

Pass `model` and optional `agent` and `reasoning_effort`. A successful `selected` object goes directly into `create_room.seats` or `add_seat.seat`. Resolution starts no session. A seat retains its original agent, model and native session after preference changes.

Match whole words without regard to case, spaces, hyphens, underscores or dots. Compare numeric version components within one model line. An explicit version must match exactly. A bare name selects the newest version on the chosen route. If several provider routes match, choose a route first, even when their versions differ. For a recognized Claude Code alias, Confer formats an explicit version as a full native ID. The CLI verifies access and version availability at dispatch. Request special variants such as Fast, orchestrators, blends and dated snapshots explicitly. When a route offers both a base ID and reasoning variants for the same version, Confer uses the base ID by default. A matching effort suffix takes precedence for a requested reasoning level.

An explicit agent or route overrides preferences for one call. Active temporary rules take precedence over permanent rules. Within each layer, the full model name or its complete short name (the name after the family) takes precedence over a family. Other search terms do not activate preferences. A version-specific rule applies to that version only. For a bare name, Confer checks version-specific rules against the newest matching version. If such a rule applies, Confer uses its version to expand a matching native alias before it considers a fallback. With no rule, Confer prefers a unique native agent. It returns `selected: null` for ambiguous names or routes, unsupported choices or known exhaustion without an authorized alternative. Check `reason`, `preference`, `alternatives` and `unavailable_catalogs`. No tool retries a delivery.

### `model_preferences`

Use `action: "list"` to inspect active preferences. The optional `model` filter matches a stored key. With `action: "set"`, supply a model or family and an ordered `prefer` array of agent IDs or exact route IDs. The array also accepts a JSON array string. For a future RFC 3339 `until` timestamp, the rule overrides the permanent choice until that instant. An expired override has no effect, even across restarts. No timer is required.

Only save a rule on explicit user instruction. A later entry in the order authorizes selection before dispatch if an earlier route is absent or known to be exhausted. A failed catalog lookup or ambiguous match requires a decision. Unknown quota alone never triggers a switch. Use `action: "clear"` with the stored key to remove both layers, or add `temporary_only: true` to retain defaults. The explicit key `*` clears all scopes.

Hosts share `$XDG_CONFIG_HOME/confer/model-preferences.json` (default `~/.config/confer/model-preferences.json`). A separate file lock serializes changes across processes. Each change reads the current file and replaces it atomically. Invalid data stops the operation. The room cache, credentials and native sessions remain separate.

To test without a model call, start two `confer mcp` connections with the same temporary `XDG_CONFIG_HOME`. Use `list_models` to find a route. Set a family preference on one connection, then resolve a model on the other. Confirm the route and reason. Clear the family and confirm that the default returns.

### `roles`

Use this tool without a workspace to manage reusable seat presets. Pass `action: "list"` with an optional `name` filter to read saved roles. Pass `action: "set"` with `name` and at least one of `agent`, `model`, or `instructions`. Role names use 1 to 64 ASCII letters, digits, hyphens, or underscores, starting with a letter or digit.

Save or delete roles only on explicit user instruction. When a role sets `model` without `agent`, seat creation resolves that model through `resolve_model` and active `model_preferences`. When a role omits both `agent` and `model`, seat creation selects a locally ready agent and prefers agents other than the host. A role that sets `reasoning_effort` must also set `agent` or `model`.

Explicit seat fields override preset fields for one seat. If the seat overrides `agent` to a different agent, Confer drops the preset `model` and `reasoning_effort` unless the seat sets them. If the seat overrides `model` and omits `reasoning_effort`, or sets `reasoning_effort` to an empty string, Confer omits the preset `reasoning_effort`. When both the role and the seat specify `instructions`, Confer joins them with a blank line in role-then-seat order. When the seat omits `name`, Confer uses the role name as the base seat address. Unknown role names fail without changing room state.

Pass `action: "clear"` with `name` to delete one role, or pass the literal `*` to clear all roles. Hosts share `$XDG_CONFIG_HOME/confer/roles.json` (default `~/.config/confer/roles.json`) under a separate file lock and atomic replacement. Invalid JSON stops the operation and leaves the file unchanged.

### `create_room`

Creates a room for the host task's supplied workspace.

Input:

- `workspace`: required absolute directory from the current host task;
- `name`: optional human-readable room name;
- `target_size`: optional positive execution seat count, excluding the host; no default or fixed upper bound;
- `host_agent`: optional current host ID when automatic detection is unavailable;
- `seats`: optional external seat specifications.

Output includes the room ID, normalized workspace, roster, and readiness results. It never sends a task.

### `add_seat`

Adds one private seat using `room_id`, the host-verified workspace root in `workspace`, and `seat`. The seat uses the same agent, model, effort, name, and instruction fields as room creation. Existing and retired seat names remain reserved. Output includes the updated room and readiness results.

### `retire_seat`

Retires one seat by name or ID using `room_id`, `seat`, and the host-verified workspace root in `workspace`. Queued or running deliveries in this process and active seat leases block retirement with `seat_busy`. Retirement preserves the native session mapping but is irreversible. After a Codex seat with a recorded thread retires, Confer archives that thread with app-server `thread/archive`. The thread then leaves the recent list of Codex. Archiving is best effort. If it fails, for example because another process holds the thread, Confer writes the error to its stderr and the retirement still succeeds.

### `list_rooms`

Lists rooms. `scope` defaults to `current`, which requires the host task's absolute directory in `workspace` and normalizes it like creation. `all` returns metadata for every recorded workspace without requiring a workspace or inspecting the MCP process working directory. The bundled Skill uses this when the user explicitly asks to recover an earlier room; other callers decide their own discovery workflow. Discovery does not authorize operating on rooms outside the host task's workspace.

Output includes room ID, name, participants, native-session availability, and timestamps. Each seat includes `resume_command`, `previous_delivery_uncertain`, and `uncertain_delivery_id`. It never returns message content.

Input accepts an optional `full_output` boolean that defaults to `false`. When the serialized list exceeds 8,800 UTF-8 bytes and `full_output` is `false`, Confer keeps the newest rooms first and sets `omitted_rooms`. If the newest room alone exceeds the budget, Confer trims lower-priority seats in that room and sets `omitted_seats`. When `full_output` is `true`, `list_rooms` returns every matching room and seat without omission.

### `send_message`

Sends one message to one seat, selected seats, or all external seats.

Input:

- `room_id`;
- `workspace`: the host-verified workspace root;
- `recipients`: one or more seat names or IDs, or `*` for broadcast;
- `message`.

Each recipient gets a receipt and `delivery_id` for `wait_output`. Receipts include `accepted`, `error`, `previous_delivery_uncertain`, `uncertain_delivery_id`, and `resume_command`. An uncertain seat returns `accepted: false` without queueing. Use `wait_output` for delivery status.

### `clear_uncertain_delivery`

After inspecting native work, supply `room_id`, verified `workspace`, seat name or ID in `seat`, and the observed `uncertain_delivery_id` in `delivery_id`. A busy seat returns `seat_busy`. A changed marker fails without clearing it. An empty marker is already clear. Output contains room metadata. This action sends no message.

### `cancel_delivery`

Cancels deliveries known to the current live MCP process. Requires `room_id`, the host-verified workspace root in `workspace`, and a nonempty `delivery_ids` list. The scope matches `wait_output`.

The result contains one delivery entry per requested ID, in input order. Queued deliveries become `cancelled` and never dispatch. Running ACP deliveries receive `session/cancel`. Running Codex deliveries receive `turn/interrupt`. Claude, Antigravity, Devin, and Pi bridges terminate their process group on Unix. If a native cancellation does not finish within three seconds, Confer terminates the child process group on Unix.

Native cancellation preserves the existing adapter lifecycle and lets the agent acknowledge the end of its turn. Unconditional process termination is the simpler alternative, but it provides no native completion response. Confer uses it only for CLI bridges and native cancellation timeouts.

Each adapter starts in a separate process group on Unix. Forced termination kills that group. For every caller cancellation, Confer scans and stops tool descendants before it disconnects the Agent, including when the Agent acknowledges native cancellation. Forced termination also scans and terminates descendant groups, including separate shell tool groups. Each scan has a one-second limit. A failed scan marks the result uncertain. A `cancelled` result only confirms that the process tree Confer can track stopped. Detached or reparented processes, such as background daemons or development servers, can continue running. The host must inspect these processes separately. On non-Unix platforms, termination stops only the direct child. Descendant termination is not guaranteed there.

After forced termination, Confer waits up to three seconds for the child to exit. The tool waits up to eight seconds for adapter cleanup and session persistence. If cleanup exceeds that limit, it returns `timed_out: true` and `previous_delivery_uncertain: true` for unfinished deliveries. This timeout affects only the response. Those deliveries remain `running` until cleanup finishes. Confer releases the seat lease before it returns `cancelled`. If process termination or reaping fails, the result reports `previous_delivery_uncertain: true`. This flag means native work is not confirmed stopped, even when the delivery is `cancelled`. A partial answer, when available, has `answer_incomplete: true`. An adapter or persistence error remains available in `error`. Finished deliveries keep their current status and output. Confer marks an answer complete at ACP `end_turn`, Codex `turn/completed`, or a final CLI result. Later cancellation during close, unsubscribe, or process reaping cannot change that answer to `cancelled` or incomplete. Unknown IDs use the same unknown or expired delivery error as `wait_output`.

Cancellation does not retire the seat or undo side effects. Queued deliveries proceed only if cleanup leaves no uncertain marker. Otherwise, they fail before dispatch. Inspect native work, then clear the marker before sending again. Later sends resume the recorded session. If no ID was observed, the cancellation result explains that the next explicit send creates a new native session.

When serialized output exceeds 8,800 UTF-8 bytes, `cancel_delivery` folds long fields, sets `output_folded` to `true`, and keeps `answer_incomplete` unchanged. If fixed metadata across many deliveries exceeds the budget, Confer keeps leading entries and reports the rest in `omitted_deliveries`. Call `wait_output` with `delivery_ids`, `timeout_ms` set to `0`, and `full_output` set to `true` to read unfolded delivery output.

### `wait_output`

Confer keeps the 64 newest terminal deliveries per room and any older results that a wait or cancellation still needs. Without `delivery_ids`, Confer selects active deliveries first, then terminal deliveries, newest first in each group. The selection and order stay fixed for the call. Explicit IDs keep their order and duplicates. The tool requires `room_id` and the host-verified workspace root in `workspace`. `timeout_ms` defaults to `120000`, accepts `0` for an immediate snapshot, and is capped at `600000`.

Output includes delivery status, final answer, error, and `resume_command`. Status is `queued`, `running`, `completed`, `failed`, `cancelled`, or `awaiting_answer`. A resume command enters the workspace and opens the native session interactively. Cursor ACP sessions are separate from CLI chats and return no command. Do not resume while that seat has queued or running deliveries: two processes can write the same session. Thinking, token deltas, and intermediate tool events are excluded. A timeout returns current results without cancellation. `cancelled` is terminal. `answer_incomplete: true` marks a partial answer.

For a Codex or Cursor question, Confer stops the native turn through native cancellation and returns the question in `question`. A clean stop returns `awaiting_answer` and sets `completed` to true. Text before the question stays complete. Caller cancellation stays `cancelled`. The host must supply an answer as a new message to the same seat. No native question request remains open. Confer neither fabricates an answer nor skips the question. If cleanup fails without caller cancellation, Confer returns `failed` with the question and error. Questions are lost on MCP exit.

Input accepts an optional `full_output` boolean that defaults to `false`. When `full_output` is `false` and serialized output exceeds 8,800 UTF-8 bytes, Confer allocates space across variable fields with water-filling. Short answers and short errors keep their full text, while longer answers, errors, or oversized questions fold from head and tail. Folded deliveries set `output_folded` to `true` without changing `answer_incomplete`, and include a recovery hint with the folded UTF-8 byte count. If fixed metadata across many deliveries exceeds the budget, Confer keeps leading entries and sets `omitted_deliveries`. When `full_output` is `true`, `wait_output` skips terminal sanitization and folding and returns lossless in-memory output.

## CLI surface

The CLI manages the MCP server and the bundled Skill. It also shows local MCP processes and running seats.

```text
confer status
confer mcp
confer mcp capabilities [--format text|json]
confer mcp install [--agent <id>]... [--dry-run] [--bin <path>]
confer mcp uninstall [--agent <id>]... [--dry-run]
confer skill install [--scope user|project] [--agent <id>]... [--dry-run] [--yes]
```

`confer mcp` serves stdio MCP. Room operations are not exposed as ordinary CLI commands.

MCP and Skill installation are deliberately independent. `confer mcp install` never installs the Skill, and `confer skill install` never changes MCP configuration. Both installation commands support the same sixteen hosts in the two tables.

`confer skill install` embeds the [canonical Skill](../skills/confer/SKILL.md) and delegates target paths, conflict protection, updates, scope, and dry-run reporting to Kitup. User scope is the default. In a non-interactive shell, specify `--scope user` or `--scope project`, or use `--yes` to accept user scope.

`confer mcp install` follows each host’s supported registration mechanism. Repeated installation updates the Confer-owned registration without deleting unrelated MCP entries. Uninstall removes only the `confer` entry.

Explicit selection of a file-backed host edits its user MCP configuration without requiring its CLI on `PATH`.
This applies to Cursor, Copilot, Kimi Code, Devin, OpenCode, Rx, Pi, Antigravity fallback (`~/.gemini/config/mcp_config.json`), and all five additional hosts in the second table.
Default selection and `--agent '*'` discover executables on `PATH` for the sixteen hosts: `claude`, `codex`, `agent` or `cursor-agent`, `grok`, `agy`, `copilot`, `kimi`, `devin`, `opencode`, `rxa`, `pi`, `gemini`, `qwen`, `droid`, `qoder` or `qodercli`, and `kiro-cli` or `kiro`.
The three CLI-only hosts (`claude`, `codex`, and `grok`) require their CLI on `PATH`.
Rx installs user Skills in `~/.agents/skills` and project Skills in `.agents/skills`, regardless of `RX_HOME`. Default Skill selection requires `rxa` on `PATH` for Rx. This requirement matches MCP discovery.
File registration accepts JSON. Invalid JSON, JSONC comments, layered configuration barriers (such as `opencode.jsonc`, `OPENCODE_CONFIG`, or `OPENCODE_CONFIG_DIR`), and malformed install targets fail without changing the file.
Existing non-stdio `confer` entries are not replaced or removed. Existing stdio entry options and unrelated configuration remain intact.
Copilot entries write `type: "local"` and default `tools: ["*"]`. Devin entries write `transport: "stdio"`.
Registration does not establish participant readiness or authentication. Restart the host or reload its MCP configuration after installation.

Pi sets `PI_CODING_AGENT` for host detection. Pi Skill installation uses `~/.pi/agent/skills` for the user and `.pi/skills` for a project. The `PI_CODING_AGENT_DIR` override selects the directory for `mcp.json` and user `skills/`. MCP installation expands a leading `~` and rejects relative paths in `PI_CODING_AGENT_DIR`. Skill installation resolves relative paths from the launch directory inside `HOME`.

OpenCode registration writes a local MCP entry with a command array and `enabled=true`, preserving unrelated configuration.
OpenCode sets `OPENCODE=1` on inherited MCP processes, which Confer uses for host detection.
The added hosts need no seat exclusion because they have no seat adapter. They can supply their ID in `create_room.host_agent`.
MCP installation does not change host detection or seat selection.
Default Skill selection requires `gemini` on `PATH` for Google Gemini CLI, matching MCP discovery.
The shared `~/.gemini` directory alone does not select Google Gemini CLI. Explicit `--agent gemini-cli` does not require its executable.

## Adapter contract

Confer prepends this fixed preamble to every delivery, before any seat instructions and the message:

> Do not call Confer MCP tools. Respond directly to the room host. If a required task premise proves false or the requested action conflicts with observed code or facts, stop. Report the conflict and evidence to the host instead of working around it.

This instructs the seat to stop and report conflicting evidence. Confer does not enforce the seat's compliance.

Every adapter must:

- resolve its supported executable without scanning unrelated agents;
- perform a local readiness check without a model call;
- create a native session on first send and capture its stable ID;
- resume exactly that session for later messages;
- pass the selected model and reasoning effort when supported;
- run in the room’s stored workspace root;
- extract the final assistant answer from machine-readable output;
- return native failures without retry or fallback.

Confer redacts known secret values from formatted adapter errors and `stderr`. It uses values from its process environment and local Rx credential stores.

Confer owns the FIFO Queue above every adapter. Each queued delivery opens one ACP connection, runs one native agent process, and resumes the seat's recorded native session when one exists. Session history replay is excluded from the current answer. After a terminal response, Confer closes the connection and reaps its child. Without cancellation, native ACP, Codex, Devin, and Pi reap paths kill only the direct child if it remains alive after three seconds. They then wait for that child to exit. Claude and Antigravity wait for natural exit. After direct child exit, Claude, Antigravity, and Devin drain `stdout` for up to 250 ms. A descendant that inherits the pipe cannot hold the seat lease open. Caller cancellation triggers descendant cleanup. A question alone starts a three-second grace period before forced termination. The worker waits for the previous adapter and session persistence to return before it dispatches the next delivery. A tool timeout does not bypass that wait. Uncertain native work can remain unconfirmed after the adapter returns. There is no idle process pool.

Pi stores sessions in its native session directory. Confer records the session ID once Pi writes the session file. Subsequent deliveries and the interactive resume command use `pi --session <id>` in the room workspace. When `PI_CODING_AGENT_DIR` is set, the interactive command includes the absolute configuration path via `--agent-dir`. Confer checks the restored ID and requires a nonempty history before it sends a follow-up. The Pi bridge waits for `agent_settled` and returns only text from the last completed assistant message. An extension dialog that requires user input stops delivery without an automatic answer.

Rx seats use native ACP `session/load`. Each session remains in the original `$RX_HOME` store. When a seat sets `model`, Confer passes `--model` and the matching `--provider` flag to `rxa acp` at launch. Confer passes `RX_NO_UPDATE=1` and `RX_NO_INSTALL=1` so the backend cannot prompt to install or update itself during a delivery. Cursor seats use its ACP session store. Old headless Cursor session IDs are not migrated and require new seats. Copilot seats use its native session store through ACP `session/load`; replayed history is excluded from the current answer. Kimi Code and OpenCode seats use native ACP `session/resume`. Devin seats resume with `devin --resume` against the session ID read from its per-delivery ATIF export. Codex seats resume with app-server `thread/resume`. If that request fails and `thread/unarchive` for the same thread succeeds, the thread was archived, and Confer sends `thread/resume` once more. Otherwise Confer reports the resume error together with the unarchive error. If the app-server connection fails, Confer does not try `thread/unarchive`. Other native session stores are not rewritten. An observed session ID remains available when the prompt fails; a missing or stale ID never triggers silent replacement. A native ACP session whose model or effort configuration fails before its first prompt is not recorded, because no native work has started; the next message to that seat starts a new native session.

Model and reasoning fields are requests to the native CLI. An unsupported value must produce a clear adapter error rather than silently selecting another model.

## Permissions and filesystem

Confer uses the room workspace as each child process working directory. It does not create filesystem isolation. Independent seats may therefore read or modify the same files even when their messages are isolated.

Confer launches every seat with that agent's full-permission setting so a non-interactive process is never blocked on an approval prompt it cannot answer: Claude and Antigravity receive `--dangerously-skip-permissions`; Codex receives app-server `approvalPolicy: never` and the full-access sandbox policy; Cursor receives `--trust --force`; Grok receives `--always-approve` and ACP `yoloMode`; Copilot receives `--allow-all`; Kimi Code receives ACP `mode=auto`; OpenCode receives `OPENCODE_PERMISSION={"*":"allow"}`, ACP `mode=build`, and `allow_once` answers to any remaining ACP permission requests; and Devin receives `--permission-mode dangerous` with `--respect-workspace-trust false`. Pi runs tools with the current user's permissions and keeps its own project trust settings. Rx advertises no permission modes or permission requests. Its tools run with the user's permissions and without sandbox isolation. Seats therefore run with the authority of the local Confer process and without sandbox isolation. Explicit task instructions remain the only limit on what a seat is asked to do. For OpenCode, the injected `*` rule also overrides earlier rules in its permission config, including `deny` rules and tools disabled through `tools`; rules its config places after `*` or under a specific agent still apply, and an `ask` from such a rule inside an OpenCode subagent blocks the delivery.

## Errors

Tool errors must identify the room, seat, agent, and failing operation when those values exist. Expected error classes include:

- unsupported or locally unavailable agent;
- missing or stale native session;
- invalid room for the current workspace;
- duplicate or unknown seat address;
- native CLI launch, parse, authentication, model, permission, or concurrency failure;
- unknown or expired in-memory delivery ID for `wait_output` or `cancel_delivery`;
- empty `delivery_ids` for `cancel_delivery`;
- timeout with partial results.

Confer must not reinterpret a failed send as success or silently replace a stale native session. It refuses dispatch while an uncertain marker exists and never automatically retries a message that could have executed. The caller must inspect native work before clearing uncertainty.
