# Settings

COMPLETE-ME works without any of these. Each is an environment variable. Put it in the file your
shell reads at start, before the line that loads COMPLETE-ME:

| shell | file | line |
|---|---|---|
| fish | `~/.config/fish/config.fish`, or once at the prompt with `set -Ux` | `set -gx COMPLETE_ME_NO_CLIPBOARD 1` |
| Bash | `~/.bashrc` | `export COMPLETE_ME_NO_CLIPBOARD=1` |
| zsh | `~/.zshrc` | `export COMPLETE_ME_NO_CLIPBOARD=1` |

fish loads COMPLETE-ME before `config.fish`. What is read at start (marked with *) needs `set -Ux` there.

## Switching a part off

Every part is on by default. `1` switches it off. Unset, empty and `0` leave it on, in every shell.

| setting | what goes away |
|---|---|
| `COMPLETE_ME_NO_CLIPBOARD` | The clipboard as a candidate, such as a copied URL after `git clone`. |
| `COMPLETE_ME_NO_HISTORY` | Arguments and values from your history. |
| `COMPLETE_ME_NO_PREGEN` * | Learning a command in the background after you ran it. Tab still learns it. |
| `COMPLETE_ME_NO_KEYS` * | The alt-keys. Tab and Enter stay. In Bash and zsh the snippet abbreviations go too. |
| `COMPLETE_ME_NO_ABBRS` * | Snippet abbreviations such as `,for`. |
| `COMPLETE_ME_NO_CALC` * | Answers on Tab and receipts on Enter for a calculation. |
| `COMPLETE_ME_NO_SWITCHES_ON_SPACE` | Switches on an empty word where something else belongs. |
| `COMPLETE_ME_NO_REMOTE` | Questions to GitHub, Kubernetes, cloud and Proxmox servers. Local values stay. |
| `COMPLETE_ME_NO_LOG_CATALOG` | Collecting names from the macOS log in the background. |
| `COMPLETE_ME_NO_PLUGINS` * | zsh only: loading zsh-autosuggestions and zsh-syntax-highlighting. |
| `COMPLETE_ME_QUIET` * | Bash only: the message that this Bash is too old. |

fish has two more of its own. Any value switches the part off:

| setting | what goes away |
|---|---|
| `complete_me_no_bash` | Translating Bash typed into fish. |
| `complete_me_no_abbrs` | The same as `COMPLETE_ME_NO_ABBRS`. |

## Adding or changing something

| setting | default | what it does |
|---|---|---|
| `COMPLETE_ME_ALIAS_SHELL` | the shell you are in | `fish`, `bash`, `zsh` or `all`: for whom `alias` and `func` write without `--shell`. |
| `COMPLETE_ME_PROXMOX_IP` | off | `1` adds the addresses of a guest once a prefix leaves only one. |
| `COMPLETE_ME_LAMBDA_API_KEY` | none | The key for listing Lambda Cloud instances. |
| `COMPLETE_ME_DREAMHOST_API_KEY` | none | A DreamHost key that may only list DNS records. |
| `COMPLETE_ME_GEN_TIMEOUT` | `120` | Seconds that one command may take in `gen --all-on-path` and its like. |
| `COMPLETE_ME_SYSTEM_DIRS` | the system's | Folders that `gen --all-executables` adds, with `:` between them. |
| `COMPLETE_ME_APP_DIRS` | the Applications folders on macOS | Folders in which it looks for app bundles, with `:` between them. |
| `COMPLETE_ME_SANDBOX` | on | `off` runs `--help` without the sandbox. Leave it on unless the sandbox cannot start. |
| `COMPLETE_ME_CLIPBOARD` | the real clipboard | A text that is used in its place. Meant for tests. |

The installer reads two:

| setting | default | what it does |
|---|---|---|
| `COMPLETE_ME_HOME` | `~/.local/share/complete-me` | Where it puts the source when it was not started from a checkout. |
| `COMPLETE_ME_REPO` | the public repository | Where it fetches the source from. |
