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

## Install the required programs

Duo plus Lody needs three programs that this directory does not include. Install all three before you use a worktree or merge a pull request. Lody is the host. This list does not install Lody again.

`gmc` creates the Git worktree. `pre-ship` checks the commit. `land` watches CI and merges an eligible pull request.

1. Install [gmc](https://github.com/samzong/gmc) with `brew install samzong/tap/gmc`.
2. Install [pre-ship](https://github.com/samzong/pre-ship) with the commands below. If its README shows a different version pin, use that pin.

```bash
uv tool install git+https://github.com/samzong/pre-ship@v0.1.2
pre-ship install
```

3. Link the [land](https://github.com/samzong/samzong) skill from `skills/land` in that repository into the same skills root as Duo.

`land` squash-merges a personal repository when the `gh` login equals the repository owner. Use the login of the person who runs `gh` on this machine. On an organization repository, `land` does not merge the pull request.

## Install the optional programs

These programs are optional. Duo plus Lody runs when they are absent. Install one only when you want that step.

Install [recall](https://github.com/recall-org/Recall) with `brew install samzong/tap/recall`. Link [liability-review](https://github.com/samzong/samzong) from `skills/liability-review` in that repository into the same skills root as Duo.

## Put two sentences in the global AGENTS.md

Codex reads one global instruction file for every repository. The file is `~/.codex/AGENTS.md`. If `CODEX_HOME` is set, use that directory instead of `~/.codex`. If `AGENTS.override.md` in that directory is not empty, Codex reads the override file and skips `AGENTS.md`.

Put the two sentences in the file Codex reads. If the host reads a different global `AGENTS.md`, put the same block in that file. A repository `AGENTS.md` does not replace the global file. The word I in the block means the owner of the global file. Copy the block unchanged.

```markdown
I have ADHD. State the conclusion first. Use plain causes and examples until I can judge. Wait to show the derivation until I ask. Do not stack jargon, flattery, roleplay, or extra options. For a hard choice, give the recommendation, the strongest alternative, and the facts that decide it.

Unless I explicitly ask otherwise, speak to me in Chinese. Write code, commits, pull requests, issues, and documents that enter Git in English.
```

## Lody roles

Install Lody on this machine. Open Settings, then Agent Roles. Create Builder, Reviewer, Fast, and Head from [references/agent-roles.md](references/agent-roles.md). Bind a model to each role on that screen.

Point each host hook at `<skill-dir>/scripts/lody-shim hook`. `<skill-dir>` is this directory. The relationship rules are in [references/lody-session-hook.md](references/lody-session-hook.md). The shim reads the role list at runtime. A role change does not require an edit to the script.

## Board

On macOS, run `scripts/install-app.sh` from this directory. The script builds `Duo.app` in `~/Applications`. The board listens on `127.0.0.1:47321`.
