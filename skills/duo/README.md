# Duo

Duo runs one task in the current session, or it splits independent work across Builder, Reviewer, Fast, and Head. The host selects the model. This skill does not name a model or a model version.

This directory is one skill. It contains `SKILL.md`, `agents/openai.yaml`, `scripts/`, `references/`, and `assets/`. `scripts/lody-shim` opens a Lody session from a host outside Lody. `scripts/board.sh` serves the local wave board. The agent contract is in [SKILL.md](SKILL.md).

## Install Duo

`confer skill install` embeds only the Confer skill. It does not install Duo. Link or copy this whole directory. A partial copy does not run the shim or the board.

1. Install Confer with `brew install samzong/tap/confer`.
2. Run `confer skill install` for your agent.
3. Link this directory next to the installed Confer skill.

```bash
ln -s <clone>/skills/duo <skills-root>/duo
```

The link must sit next to `confer/` so `../confer/SKILL.md` resolves.

## Install the related programs

Duo calls these programs. This directory does not include them. Install a program before you run a step that names it.

1. Install [gmc](https://github.com/samzong/gmc) for Git worktrees with `brew install samzong/tap/gmc`.
2. Install [pre-ship](https://github.com/samzong/pre-ship) for the commit gate. If its README shows a different version pin, use that pin.

```bash
uv tool install git+https://github.com/samzong/pre-ship@v0.1.2
pre-ship install
```

3. Install [land](https://github.com/samzong/samzong), [liability-review](https://github.com/samzong/samzong), and [ship](https://github.com/samzong/samzong) from that repository. Link `skills/land`, `skills/liability-review`, and `skills/ship` into the same skills root as Duo.

`land` squash-merges a personal repository only when the repository owner and the `gh` login are both `samzong`.

## Lody roles

Install Lody on this machine. Open Settings, then Agent Roles. Create Builder, Reviewer, Fast, and Head from [references/agent-roles.md](references/agent-roles.md). Bind a model to each role on that screen.

Point each host hook at `<skill-dir>/scripts/lody-shim hook`. `<skill-dir>` is this directory. The relationship rules are in [references/lody-session-hook.md](references/lody-session-hook.md). The shim reads the role list at runtime. A role change does not require an edit to the script.

## Board

On macOS, run `scripts/install-app.sh` from this directory. The script builds `Duo.app` in `~/Applications`. The board listens on `127.0.0.1:47321`.
