# Completion reference

COMPLETE-ME integrates with fish 4+, Bash 4.2+, and zsh on Linux and macOS. It can generate
completions from help, manuals, and script source. Live providers handle arguments whose values
depend on a running service, local project, configured account, or repository.

## Generate for every command

Completions are generated on the first Tab for each command. To generate ahead of time for
everything at once:

    complete-me gen --all-on-path              # every command on PATH (first of each name)
    complete-me gen --all-executables          # also system dirs and application bundles
    complete-me gen --all-executables --list   # what would be generated, and from where
    complete-me gen --all-on-path --limit 100  # a sample first

The installer does the first two with `--generate path` and `--generate all`, and asks when you run it by hand.

- **--all-executables** adds `/bin`, `/sbin`, `/usr/bin`, `/usr/sbin`, `/usr/local/bin`,
  `/usr/local/sbin` and `/opt/homebrew/{bin,sbin}` when they are not on PATH, and the programs in
  the `MacOS`, `bin`, `sbin`, `Helpers` and `libexec` folders of `/Applications/**.app`,
  `/System/Applications` and `~/Applications`. Bundle programs are never run: only their
  manual page and a static read of scripts are used. Their completions apply when you type the
  program's path, and a command on PATH with the same name always wins.
- Commands that fish already completes are left alone, so their completions are not shadowed.
  **--force** regenerates everything, including those.
- Runs are resumable: results younger than a week, made by the same version, are kept, so
  running again continues where a run stopped. After an upgrade the next run regenerates them.
  **--refresh** regenerates what COMPLETE-ME generated before.
- **--jobs N** sets how many commands are processed at a time (default: half the CPUs, at most
  eight). One bulk run is allowed at a time.
- Each command is worked out in its own process and gets two minutes
  (`COMPLETE_ME_GEN_TIMEOUT=SECONDS` to change). One that takes longer is skipped, reported as
  timed out, and not retried for a week unless you pass **--force**.
- Each command's outcome is written to `~/.cache/complete-me/log/gen-all.tsv`: generated (with
  option and subcommand counts and sources), up to date, native, nothing found, timed out, refused or
  failed.

### Man pages with verbs

Tools like `tmutil`, `hdiutil`, `diskutil`, `launchctl`, `security` and `defaults` document every
verb in one man page. COMPLETE-ME reads the page's mdoc source (`man -w`, gzip'd pages and `.so`
redirects included), so each verb gets the options listed under it:

    hdiutil attach -mo<Tab>      # -mount -mountpoint -mountrandom -mountroot: attach's own
    hdiutil create -mo<Tab>      # -mode: create's, not attach's
    tmutil startbackup -<Tab>    # -a --auto, -b --block, -r --rotation, -d --destination

fish ships its own completions for `tmutil`, `diskutil`, `launchctl` and `defaults`, and
COMPLETE-ME leaves those alone; the models above apply in bash and zsh, and in fish after
`complete-me gen --force NAME`.

- A verb is an item in a VERBS, COMMANDS or SUBCOMMANDS section when the synopsis takes a verb
  (`Ar verb`, `Ar subcommand`, or names one), or anywhere else when three or more items are words
  of the synopsis (`defaults read`). A COMMANDS section of a program with its own prompt (`ed`,
  `sftp`, `tftp`, `mg`) is not a list of verbs.
- Options in a list under a verb, in the verb's head (`Op Fl a | -auto`), or in a "VERB
  OPTIONS" section belong to that verb. Letter clusters (`Op Fl ap`) are split unless the page
  defines the word as a flag (`-force`).
- `--help` and the rendered page only add options the source does not mention anywhere, so a
  tool whose `--help` prints every verb's usage does not put verb flags back at the top.
- Subcommands that `--help` or the rendered page also list are still asked `SUB --help`, as
  before, and add the options the page lacks; verbs only the page names are not run.

On this Mac, 32 of the 1,186 mdoc pages in `/usr/share/man` have verbs, and 267 options moved
from the top level to their verb.

### Tools whose forms are known

A list of options cannot say that one letter means a key file in one call and a name in the next,
or that a device belongs at the end. For some tools COMPLETE-ME knows the *forms*: one for each
line of the synopsis, with the switches it needs, the ones it allows and its operands in order.
The words typed so far rule forms out, and Tab offers what the remaining ones can take:

- After a space: first the operands or subcommands that can stand there, then the switches.
  While the tool still needs a switch to say what to do, those switches come first.
- After `-`: the switches of the forms that still fit, and no others.
- A value that has a name but no list, such as a credential ID, shows its name and what you gave
  to the same slot before. Files appear only where a file belongs. fish shows the name beside the
  switch, zsh above the list, and bash prints it on the second Tab.

Set `COMPLETE_ME_NO_SWITCHES_ON_SPACE=1` (exported) to keep switches off the empty word where
something else can stand there. They still complete once you type `-`. In bash this also holds for
tools without forms.

A tool with forms is never started to read its help. `complete-me show TOOL` prints its forms, and
`complete-me specs` lists every tool that has them.

#### Write a spec

Forms are data. Your own go in `~/.config/complete-me/specs/TOOL.yaml` (below `XDG_CONFIG_HOME`
when that is set). A file there replaces a built-in spec of the same name. Run
`complete-me gen TOOL` once if the tool had completions before; later edits work at the next Tab.

```yaml
tool: keybox                # the same as the file name
switches-first: true        # the tool reads no switch behind an operand
# action-first: true        # the first needed switch must be the first word, alone
values:
  owner: {about: who the entry belongs to}
  key-file: {kind: file}
  shape: {kind: choice, choices: {round: a round one, square: a square one}}
  box: {about: path of the box}
switches:
  -A: Add something
forms:
  - about: Add an entry
    needs: [-A, -k owner]
    allows: ["-s|--shape shape"]
    operands: [box]
  - about: Add keys
    needs: [-A, -b, -k key-file]
    says: {-b: Keep it as a blob}
    operands: [box, "[shape]"]
```

- **Values:** `kind` is `file`, `dir`, `choice`, `number` or `text` (the default). `name` replaces
  the key as the name shown.
- **Live values:** `live: fido2-devices` lists the security keys plugged in, `commands` the commands on
  PATH, `generated-commands` those with generated completions, and `providers` the names
  that `live --coverage` takes. A spec can name a list that
  COMPLETE-ME has, never a command.
- **Switches:** `-s|--shape` are two spellings, the word after them names a value, and `...` at the
  end means it can be repeated. `switches` describes a switch in general, `says` in one form.
- **Operands:** `box`, `"[box]"` when optional, `box...` when repeated. `operands: unknown` says
  that nobody has looked, which is different from `[]`, none.
- **Subcommands:** `commands` maps a name to `about`, `aliases`, `switches`, `forms` and further
  `commands`.

A spec cannot run anything. A file with a mistake is not used, and Tab goes on without it.
`complete-me specs` says what is wrong and where.

### Sandbox and storage

`--help` probes run in the sandbox described in the README (bubblewrap on Linux,
`sandbox-exec` on macOS). Tools whose top-level help advertises `help <command>` are also
asked `CMD help SUB` for each subcommand. Generated files live in `~/.cache/complete-me`, which
the shell hooks add to their completion paths. That keeps them apart from completions you or
your packages install, and `complete-me forget CMD` or deleting the folder removes them.

## Work inside a command line

Place the cursor at the end of a token or inside one. Tab uses the context to its left. Inside a
token, it narrows candidates to those that fit the existing suffix and preserves later arguments,
quotes, and pipeline text. For example, typing Tab at `la<Tab>.key` can fill in `laboratory.key`.
Fish lists multiple matching edits or offers them through `fzf` when available.

```text
ssh -oPub<Tab> -oIdentityFile=~/.ssh/<Tab> user@example.com
```

For generated completions, fish, Bash, and zsh use the same parser for nested subcommands,
declared aliases, separate and attached option values, short-option clusters, and the end-of-options
marker `--`. A flag declared on the active subcommand takes precedence over a flag with the
same spelling on a parent. The parser uses the options and aliases discovered for that command.

Generated files in an existing cache can be refreshed with `complete-me gen --force COMMAND`.
Use `complete-me show --json COMMAND` to inspect the model. Bash uses native Readline candidates.
Its standard completion menu lists candidate values. Fish and zsh can also show descriptions.

## Wrappers, pipelines and lists

Tab completes the command that the cursor's arguments belong to. A line can start with a
wrapper, a keyword or variable assignments. It can also follow `|`, `|&`, `&&`, `||`, `;`, `&`,
`(`, `$(` or a backtick. The `&` in a redirection such as `2>&1` or `&>` does not start a new command.

```text
sudo -u root log s<Tab>            log's subcommands
true && sudo -C 5 nmap -s<Tab>     nmap's scan types
make 2>&1 | timeout 30 rg --ty<Tab>
env FOO=1 nice -n 5 arch -arm64 log show --st<Tab>
```

COMPLETE-ME knows each wrapper's options that take a value, so it skips `-u root`, `-C 5`,
`-n 5` and `--user=root`. It also skips the operands that come before the command, such as
`timeout`'s duration and `chroot`'s new root. Supported wrappers:

- **Privilege:** `sudo`, `doas`, `pkexec`
- **Environment and priority:** `env`, `nice`, `nohup`, `setsid`, `ionice`
- **Timing and power:** `time`, `timeout`, `caffeinate`
- **Running commands from input or on change:** `xargs`, `watch`, `entr`
- **Builtins:** `command`, `exec`, `builtin`, `noglob`
- **macOS:** `arch`, `sandbox-exec`, `taskpolicy`, `xcrun`, `dtruss`
- **I/O and process control:** `stdbuf`, `chroot`, `flock`, `unbuffer`, `rlwrap`
- **Tracing and proxies:** `strace`, `ltrace`, `torsocks`, `proxychains`
- **GNU `g`-prefixed variants**

The first Tab on `sudo CMD` generates CMD's completion when CMD has none. Commands you run are
learned the same way, so `sudo defaults read | plutil -p -` teaches every command on the line.
Shell-native wrapper completions keep their own options: `sudo -<Tab>` still lists sudo's flags.
`complete-me _effective --line 'LINE'` prints the command Tab would complete.

Live values that depend on who runs the command, such as Docker, Kubernetes or GitHub, are not
looked up after `sudo` or `doas`. Root's daemon, context or login can differ from yours.
System-wide local inventories still are: `log` predicates, `dd` devices, network interfaces,
ZFS pools and `launchctl` services.

## macOS `log`

`log <Tab>` lists its commands, and each command offers only its own options. COMPLETE-ME reads
the options from the installed binary's `log help COMMAND` pages, so they match your macOS
version. On macOS 27, for example, `log show -P` is the predicate and `-p` is the process, the
reverse of the manual page. Arguments show what they expect. Enumerated ones complete their
values: `--style`, `--color`, `--level`, `--type`, `--sort`, `--last`, `--timeout`, `--size`
and `--count`. Paths complete only where `log` takes a path.

| Slot | Values |
|---|---|
| `--predicate`, `--highlight-predicate` | Predicate building blocks: fields, comparisons, values, `AND`/`OR` |
| `--process` | Running processes (names, or PIDs once you type a digit) and recently logging ones |
| `--subsystem`, `--category` | Subsystems on this Mac; the categories of the selected subsystem |
| `--sender` | Libraries and frameworks that logged recently |
| `--mode` | `key:value` pairs valid for the chosen scope, comma-separated |
| `--start`, `--end` | Today, yesterday, an hour ago, now, `@unixtime` |
| `--user`, `--timezone` | Local accounts and UIDs; `local` and zoneinfo names |

### Predicates

Tab builds a predicate one piece at a time inside one open quote. After `--predicate `, Tab
offers the fields, each with its type and meaning. Next come the comparisons that fit the
field's type. Then the values for that field:

- **`subsystem`:** subsystems on this Mac, most active first.
- **`category`:** categories of the subsystem already in the predicate.
- **`process` and `sender`:** running and recently logging ones.
- **`messageType` and `eventType`:** their fixed values.
- **`date`:** preset times, inserted as `CAST(…, "NSDate")`, the date form `log` compares correctly.

Last comes `AND`, `OR`, `AND NOT` or `)`. Shorthand (`s=com.apple.xpc and type=error`) and
aliases from `~/.logrc` also complete. In fish, choices appear in fish's pager with their
explanations. Picking one closes the quote, and the next Tab reopens an unfinished predicate.
In zsh, Tab shows only the next piece and leaves the quote open: type the closing quote yourself.

Ctrl+Alt+P (or Alt+Shift+P where the terminal reports it, as Ghostty and kitty do) opens the guided builder, also available as `complete-me log-predicate`. It walks
through four steps: field › comparison › value › next. Each step is a searchable list with
explanations. `IN` marks several values with Tab, and `BETWEEN` asks for the start, then the end. The
last step test-runs the predicate against the last minute of logs before putting it on your
command line. The builder needs fzf.

Tab never reads the log store itself. A background `complete-me _log-catalog` reads 20 minutes of
logs at most every six hours and records which subsystems, categories, processes and senders
appeared, with counts. Set `COMPLETE_ME_NO_LOG_CATALOG=1` to turn it off; subsystems with logging
preferences installed and running processes are still offered.

## Live providers

| Command | What Tab offers | Scope and availability |
|---|---|---|
| `tmux a -t ` | Sessions and their window counts | Uses the current server or the socket specified by `-L` or `-S`. Live discovery uses tmux's `-N` switch. |
| `tmux a -t work:`, `tmux select-window -t ` | Window targets and names | Other switches can select panes or clients. |
| `docker exec -it `, `podman logs ` | Container names and IDs with image and status | Uses the current daemon or configured connection. `exec` selects from running containers. |
| `docker run `, `podman image rm ` | Image references and IDs with size and age | Common network and volume arguments have their own candidates. |
| `docker --context=`, `podman --connection ` | Context or connection names, marked when current | Reads local CLI configuration, including in offline mode. |
| `docker service logs `, `docker plugin inspect `, `podman pod stop ` | Configured management targets and status | Uses the selected runtime. Docker also completes Swarm configs, secrets and stacks. Podman completes secret names. |
| `docker compose logs `, `docker-compose up ` | Services declared by the selected Compose project | Uses its file, project directory, profile, and environment-file selections. The Compose CLI must support the provider's `config` flags. |
| `docker compose --profile=` | Profile names | Uses the selected Compose config. |
| `zerotier-cli leave ` | Network IDs with name, state, type, and addresses | Lists networks joined by the current node, using the shell's existing permissions. |
| `git switch `, `git fetch ` | Refs or configured remotes, depending on the argument | Uses the current repository or the one selected by `git -C`. |
| `git log trunk..`, `git restore --source=` | Refs inside revision ranges or options | Uses local heads, tags and remote-tracking refs. |
| `git show HEAD:`, `git add `, `git restore -- ` | Revision paths, changed paths and tracked paths | Reads the tree or index. Git transport access is disabled during lookup. |
| `git worktree remove `, `git stash pop `, `git submodule update -- ` | Worktrees, stash entries and submodule paths | Reads local repository metadata. |
| `git config se`, `git config set --glo`, `git config get user.em` | Subcommands, scope flags and keys | Uses the modern subcommands with Git 2.46+, and understands legacy flag syntax. |
| `git config set --global user.email ` | Editable current value | Supports common scalar settings in the selected local, global, worktree, system or explicit file scope. |
| `gh pr view `, `gh issue close ` | Recent pull request or issue numbers with title, state, and update time | Uses the current GitHub CLI login and repository, including `-R` and `GH_REPO`. The listing is capped at 50 results. |
| `kubectl --context=`, `kubectl get pods ` | Contexts, namespaces, and common resources | Queries the configured cluster and selected namespace when required. |
| `systemctl status `, `journalctl --user-unit=` | System or user units and state | Uses the selected system or user manager. |
| `npm run `, `pnpm run `, `yarn run `, `bun run ` | Package scripts | Reads the project manifest. Workspace selection is handled by the shell's ordinary completion. |
| `just ` | Recipe names and comments | Uses Just's recipe listing, including an explicitly selected Justfile. |
| `task ` | Public tasks and aliases | Reads the selected local Taskfile. Names from included Taskfiles and computed task definitions are outside this provider's coverage. |
| `brew upgrade ` | Installed formulae and casks | Formulae show installed versions. |
| `pct enter `, `qm status ` | Numeric guest IDs, with name and state | Reads inventory on the local Proxmox node. The console slots select running guests. |
| `proxmox lab-pve pct enter ` | Container IDs on the chosen SSH node | Reads inventory over SSH using the configured alias. |
| `pct rollback 100 `, `qm migrate 410 ` | Snapshot names or cluster migration nodes | Reads the selected node's guest or cluster inventory. |
| `pvesm list `, `pvesm path fast:` | Storage IDs or volumes in the specified storage | Reads storage on the local or explicitly selected SSH node. |
| `zfs rollback tank/app@`, `zpool status ` | Snapshots or pool names | Reads the local or explicitly selected SSH node. |
| `fido2-token -I `, `fido2-cred -M `, `fido2-assert -G ` | Paths of the security keys plugged in, with maker and product | Runs the plain `fido2-token -L` and nothing else. See [FIDO2 security keys](#fido2-security-keys). |

The Docker Compose and Docker Engine providers are separate. Compose reads project configuration,
while container and image lookups use engine state. GitHub and Kubernetes can contact the currently
configured service when completing a resource. The standard live-query deadline is 350 ms per
invocation. GitHub gets 850 ms for a fresh listing and reuses successful results for 20 seconds.
Its cache is scoped to repository, command, working directory, and GitHub CLI context. Cache files
are private to the local account.

Docker and Podman command names, nested command paths, and option spellings can also come from the
installed CLI's help. Live candidates take precedence in slots with a matching provider. The
shell's completion remains available for other arguments.

`docker run --mount=type=volume,source=` offers named volumes, and `docker ps --filter=ancestor=`
offers local images. Filters are interpreted in the active command's grammar. Docker container
updates can prefill the selected container's current `--restart` policy. In Compose,
`up --scale=` inserts a service name followed by `=` so you can supply the replica count. Compose
`cp` can insert a service name with `:` for the container side of the path. Podman completes
`--pod`, `--secret`, and machine names. Secret lookup queries names and identifiers.

For `git config set`, Tab reads the same config scope as the pending write. A write without a
scope flag targets local config. The legacy `git config --global user.email ` spelling also
prefills the current value. Prefill is limited to common scalar preferences such as `user.email`,
`user.name`, `init.defaultBranch`, `core.autocrlf`, and `push.default`. Credential and
command-bearing values stay out of COMPLETE-ME's config suggestions. Diagnostics report the
lookup outcome and scope without printing the value.

### Proxmox and ZFS

Add the aliases you already use with OpenSSH to
`${XDG_CONFIG_HOME:-$HOME/.config}/complete-me/proxmox-hosts`, one alias per line. Blank lines and
`#` comments are supported. Each entry is a single alias, such as `lab-pve`. SSH options such as
`HostName`, `User`, and `ProxyJump` come from your SSH configuration. The SSH account needs
permission to run the relevant Proxmox commands.

```text
proxmox <Tab>
proxmox lab-pve pct enter <Tab>
proxmox lab-pve qm status 41<Tab>
proxmox lab-pve qm migrate 410 <Tab>
proxmox lab-pve pvesm path fast:<Tab>
proxmox lab-pve zfs rollback tank/app@<Tab>
```

`proxmox` is a shell function installed with the Bash, zsh, and fish integrations. You can also call
`complete-me proxmox lab-pve …` directly. A host by itself opens an SSH login session.
Submitting `pct enter`, `pct console`, `qm terminal`, or `qm monitor` requests a PTY from SSH.
Commands run on the alias you chose. Add each cluster node you work with and choose the node that
owns the guest.

For cluster-wide selection, add a line to
`${XDG_CONFIG_HOME:-$HOME/.config}/complete-me/proxmox-clusters` with a unique cluster name, an SSH
alias to query for inventory, then one Proxmox-node-name to SSH-alias mapping per reachable node.
All SSH aliases must already appear in `proxmox-hosts`.

```text
lab pve-a pve01=pve-a pve02=pve-b
```

Type `proxmox lab pct enter <Tab>` or `proxmox lab qm terminal <Tab>`. Fish and zsh show the
guest's name, state, and owning node. On submission, COMPLETE-ME queries the cluster again and uses
the owning node's configured SSH alias. The execution connection requires a trusted SSH host key
and checks the remote short hostname against the mapping. Place the guest ID directly after the action, including
after grouped actions such as `qm guest cmd`. Duplicate guest IDs and guests with unmapped nodes
are excluded. For node-local commands such as `pvesm` and `zfs`, use an individual SSH alias or
select a mapped node with `proxmox lab --node pve02`. An SSH login uses the same terminal handling
described above.

Tab uses bounded, read-only inventory commands over a noninteractive SSH connection. Remote
lookups require working noninteractive authentication and a trusted host key, and allow up to
1.4 seconds per query. Use `complete-me live --explain --line 'proxmox lab-pve pct enter 10'` to
inspect the selected node and lookup outcome.

Export `COMPLETE_ME_PROXMOX_IP=1` to include addresses when one guest ID matches. LXC
addresses come from static network configuration. QEMU addresses come from the running VM's guest
agent when available. The ID is the text inserted into your command, and fish and zsh can display the
name, state, node, and address alongside it. Bash's Readline menu shows IDs. Run
`complete-me live --line 'proxmox lab-pve qm status 41'` to display descriptions in any shell.

On a machine with a mounted ZFS dataset, use `complete-me zfs-path tank/app logs/<Tab>` to
browse relative paths in that dataset. Submitting the command prints the resolved local path.
The `zfs-path` shell shortcut works on any machine with OpenZFS. Give a filesystem name such as
`tank/app` or a mounted pool root such as `tank` to print its mountpoint. The helper also resolves
legacy mounts through the local mount table. Path completion follows existing directories inside
the mount and excludes paths that resolve outside it.

#### Backup and restore

```sh
vzdump <Tab>
vzdump 410 --storage <Tab>
qmrestore vault:<Tab>
qmrestore vault:backup/vm/410/2026-11-19T05:30:00Z <Tab>
pct restore <Tab>
pct restore 510 vault:<Tab>
proxmox lab --node pve02 qmrestore vault:<Tab>
```

`vzdump` lists guests on the execution node and offers configured storage that accepts backups. At the
archive position, restore commands first list eligible stores. After selecting `STORAGE:`,
`qmrestore` lists VM archives and `pct restore` lists container archives. Directory-style backup
archives and Proxmox Backup Server volume IDs are supported. Directory lookups use the configured
path on the node and require an existing mount for network filesystems. Descriptions include the
original guest ID, the current name associated with that ID if available, the archive timestamp,
and the storage ID. `--storage` offers configured image storage for VMs or root directory
storage for containers. The next guest ID is advisory. Proxmox validates that ID when you submit
the restore. Tab queries inventory. Enter submits the native backup or restore command.

### Disk, byte, and network helpers

| Example | What Tab offers |
|---|---|
| `dd if=/dev/` or `dd of=/dev/` | Linux devices and partitions with geometry, size, and mount state. Read-only devices are omitted from the output list. |
| `dd if=/dev/sda skip=` or `dd of=/dev/sdb seek=` | Partition starts relative to the selected whole disk. On a selected partition, zero is the relative start. |
| `dd if=/dev/sda ibs=` or `dd of=/dev/sdb obs=` | Logical and physical sector sizes for the respective device. `bs=` can use either side. |
| `hexdump -C -s ` with a literal filename to the right | Structural landmarks and printable-region offsets in that file. |
| `tcpdump -i `, `tshark -i `, `wireshark -i ` | Local interface names. TShark and Wireshark also suggest common `-f` capture and `-Y` display filter terms. |
| `ip link show dev `, `ip route show table `, `route add dev ` | Local interface names or standard route table names, depending on the slot. |
| `nmap -o` | Report output flags. The provider also offers help, version, and interface listing flags. |

The `dd` provider uses `lsblk` metadata. Linux partition starts use 512-byte sectors, so completion
converts them to byte offsets and inserts GNU `dd`'s `B` suffix. This keeps offsets independent of
`bs`, `ibs`, and `obs`, including when those operands are to the right of the cursor. GNU `dd` 9.1 or
later supports this suffix. The actual input and output operands are `skip=` and `seek=`.

`cm-bytes FILE` reports offsets in hex and decimal and describes each landmark. It examines up to
the first 1 MiB of the named local regular file. For a specific text match, `rg -a -b -o PATTERN FILE`
reports its byte offset. Use that offset with `hexdump -C -s OFFSET FILE`. When inspecting an
imported binary in Ghidra, compare file offsets with the program's memory map before navigating
to the corresponding loaded address.

### FIDO2 security keys

`fido2-token`, `fido2-cred` and `fido2-assert` have built-in specs for every form in libfido2
1.17.0 (see [Tools whose forms are known](#tools-whose-forms-are-known)):

```text
fido2-token <Tab>            the actions: -L, -I, -S, -C, -G, -D, -R, -V
fido2-token -D <Tab>         what can be deleted: -i passkey, -b blob, -e fingerprint, -u
fido2-token -C <Tab>         the keys plugged in, then -d
fido2-cred -V -t<Tab>        nothing: only -M takes -t
```

The line beside `-R` says that it wipes the key and does not ask first. Tab only ever runs the plain
`fido2-token -L`. Sites, credential IDs and fingerprint IDs would need your PIN, so those slots
show their name and what you typed there before.

Renaming a fingerprint is offered as `-S -e -i ID -n NAME`. The synopsis in the manual page leaves
out `-e`, but without it version 1.17.0 ignores the other two switches and sets a PIN.

### Installed shortcuts

Bash, fish, and zsh install `proxmox`, `kube`, `cm-cloud`, `zfs-path`, and `path-why` plus these shortcuts for the
corresponding `complete-me` subcommands. Your existing definitions take precedence.

`cm-alias`, `cm-bash2fish`, `cm-bytes`, `cm-doctor`, `cm-env`, `cm-explain`, `cm-find`,
`cm-forget`, `cm-func`, `cm-gen`, `cm-list`, `cm-live`, `cm-path`, `cm-recipe`, `cm-regex`,
`cm-show`, `cm-snippets`, and `cm-ssh-options`.

### Cloud and agent providers

`kube CONTEXT NAMESPACE COMMAND …` runs kubectl with an explicit context and namespace. Select
`@all` in the namespace slot to list qualified names such as `team-a/web`. The shortcut routes
`logs`, `exec`, `attach`, and `port-forward` for pods, and `get` or `describe` for a single named
resource, to the selected namespace. After selecting a pod, complete `-c` or `--container` to see its container names and images. Exec arguments after `--` pass through unchanged. Use an
explicit namespace for other kubectl commands. `kubectl` itself keeps its standard syntax.

| Provider | Examples | Data source |
|---|---|---|
| AWS CLI | `aws --profile=`, `aws --profile work eks update-kubeconfig --name `, `aws s3 cp s3://example-bucket/logs/` | Local profiles and live inventories in the selected account and region. Covers EC2 instances, ECS clusters, Lambda functions, RDS instances, and S3 buckets, objects and prefixes. |
| Vultr CLI | `vultr-cli instance get `, `vultr-cli instance create --region=`, `vultr-cli dns domain get ` | Instances, regions, DNS domains, and Kubernetes clusters in the configured Vultr account. |
| Lambda Cloud | `cm-cloud lambda instances ` | Instance ID with name, status, region and IP. Set `COMPLETE_ME_LAMBDA_API_KEY` in the environment. |
| DreamHost | `cm-cloud dreamhost records ` | DNS record names and types. Set `COMPLETE_ME_DREAMHOST_API_KEY` to a key scoped to `dns-list_records`. |
| Hugging Face | `hf download `, `hf cache rm ` | Local cache inventory, including `--cache-dir` and `--repo-type`. |

The AWS and Vultr providers use the installed CLI and its authenticated configuration. Cloud API
completion sends credentials to `curl` over stdin. DreamHost's API requires its key in the
HTTPS request query. Completion output and diagnostics omit that key and DNS record values.
`COMPLETE_ME_NO_REMOTE=1` keeps local profiles, kubeconfig contexts, Hugging Face cache entries,
and agent metadata available while disabling the new remote lookups.

S3 object tracking browses the prefix you type and shows object sizes and last-modified times
when available. Use `aws --profile work s3 cp s3://example-bucket/logs/<Tab> ./download`,
`aws s3api get-object --bucket example-bucket --key logs/<Tab> ./download`, or
`aws s3api list-objects-v2 --bucket example-bucket --prefix logs/<Tab>`. Each object lookup makes
one bounded `ListObjectsV2` request for up to 50 objects and common prefixes. Type more of the
key to narrow a busy prefix. The selected profile, region, and explicit `--expected-bucket-owner`
apply to the lookup, including selectors after the cursor. The provider requires bucket listing
access and performs a fresh listing when you request completion. AWS inventory uses standard AWS
endpoints and the credential provider configured in the trusted login environment. Completions
skip custom endpoints and per-command overrides of the AWS configuration or credentials files.
In fish, use COMPLETE-ME's Tab binding for object lookups. Fish's native completion functions
receive a truncated view of the command and apply their own settings.

The bundled agent grammar covers `codex`, `claude`, `gemini`, `agy`, `hermes`, `cline`,
`opencode`, `aider`, `cursor-agent`, `copilot`, `droid`, `qwen`, `goose`, `amp`, and `pi`.
`fx` has an extension entry because the executable name is shared by different tools. Codex
session candidates use local IDs and dates from its session index when present. Claude Code
session candidates use local project filenames. These providers avoid reading conversation
bodies for candidates.

Create `${XDG_CONFIG_HOME:-$HOME/.config}/complete-me/agents.json` for machine-specific values.
Each key names an executable. Supported entries include `commands`, `models`, `sessions`, and
per-flag `values`, with descriptions supplied as strings.

```json
{
  "codex": {
    "models": {"lab/model": "Local model"},
    "values": {"--profile": {"lab": "Lab profile"}}
  },
  "opencode": {"sessions": {"ses_example": "Workspace session"}},
  "fx": {"commands": {"models": "Local models"}}
}
```

`complete-me gen --force TOOL` generates completion definitions for a custom agent declared in
that file. The catalog stores display names and IDs. Use the agent's normal authentication for
credentials.

### Inspect live coverage

```sh
complete-me live --coverage
complete-me live --coverage --json podman
complete-me live --coverage proxmox
complete-me live --coverage qm            # a tool of a family shows the family
complete-me live --explain --json --line 'docker run --mount=type=volume,source='
```

The coverage catalog lists supported families, examples, and the data source even on an empty
runtime. It also lists the tools with forms, and whether their operands are known. For any other
tool they are unknown. `--explain` checks a particular cursor position on the installed tool and reports the
lookup outcome. The catalog also records limits such as registry-only tags, remote-only Git refs,
and filesystem paths inside a container. Those positions can still use other shell completions
where available. Plugin-defined options and arbitrary input values vary by CLI and version.

## Select the runtime

Live queries honor existing command flags and supported literal environment selectors, including
`DOCKER_HOST`, `DOCKER_CONTEXT`, `COMPOSE_FILE`, `KUBECONFIG`, `GH_HOST`, and `GH_REPO`.
You can set them in the shell or on the command being edited. The provider passes relevant
settings to its child process only.

```sh
complete-me live --line 'env -u DOCKER_HOST DOCKER_CONTEXT=work docker logs '
complete-me explain --completion --json --line 'GH_HOST=github.com GH_REPO=arf-io/COMPLETE-ME gh pr view '
```

The resolver recognizes common wrappers such as `env`, `command`, `time`, and `nice`.
It reports a blocked live scope for identity changes, unsupported wrapper options, or selectors
that require shell evaluation. Reports show the names of environment selectors and omit their
values. GitHub cache entries include the effective GitHub connection context.

Set `COMPLETE_ME_NO_REMOTE=1` to disable COMPLETE-ME's GitHub, Kubernetes resource, and Proxmox SSH completion queries.
Kubernetes context names, Git refs, tmux targets, manifests, and other local providers remain
available. In this mode Docker and Podman engine queries require an explicitly local Unix socket.
Compose project queries are also disabled because Compose files can include remote projects.
Shell-native or third-party completion scripts apply their own settings.

## Explain a completion

Pass the text from the start of the current command through the cursor. A trailing space represents
an empty argument.

```sh
complete-me explain --completion --line 'tmux -L dev a -t '
complete-me live --explain --json --line 'gh pr view -R arf-io/COMPLETE-ME '
complete-me live --current web -- docker compose logs
```

The report shows the provider, recognized slot when available, selected context or repository, query
outcome, and candidate count. `--json` returns the same information as structured data. A cache hit,
a missing tool, a timeout, a failed command, and a successful query with zero matching candidates
appear as distinct outcomes. The report omits raw subprocess errors and sensitive arguments.
If a slot has no live matches, ordinary shell completion can still apply.

## Inspect your installed shell

```sh
complete-me doctor --command cargo --json
complete-me doctor --line 'tmux -L work a -t '
```

Run `doctor` through the sourced fish, Bash, or zsh integration to see the live Tab binding and
which handler the shell selected. The report shows whether the generated cache exists and whether
its handler is loaded. With `--line`, it also runs a live lookup and reports its duration.
If the integration does not answer, `doctor` says so, names the line that loads it or tells you to run
the installer again, and ends with 1. `--json` has the same text as `advice`.
Invoke `command complete-me doctor --shell fish` to inspect on-disk state directly; that ends with 0,
and its JSON gives the binding and the handler as `unknown`.

## Manage fish functions and PATH

```fish
complete-me alias --list
complete-me func --list
complete-me func --save my_function
complete-me func mkcd 'mkdir -p $1; and cd $1'
complete-me path list
complete-me path add ~/.local/bin
```

In fish the last command delegates to `fish_add_path`, accepts its options and keeps the addition. In Bash
and zsh it changes `PATH` in the running session: at the front, or with `--append` at the end. A folder that
is there already stays where it is without `--move`. `--dry-run` only says what `PATH` would be. Functions created through
`complete-me func` are loaded in the running fish session and saved for future sessions.

Run `complete-me path why python` through the loaded fish, Bash, or zsh hook to see the selected
alias, function, builtin, or executable, followed by each executable on `PATH` in search order.
The report also identifies repeated directories. The standalone binary can inspect the inherited
`PATH`. Shell definitions and cached command lookups come from the hook.

## Environment changes

`complete-me env diff FILE` compares a file with the current exported environment. It prints the
names it would add, change, or remove. `complete-me env apply FILE` previews those changes
and prompts before applying them. Use `apply --yes FILE` to confirm up front and `env undo` to
restore the last applied change in that fish session. Undo is stored in memory and restores values,
list elements, and export and path attributes. Edits target global variables in the running fish
session. Universal variables and fish internals are protected.

The input is UTF-8 and uses one `NAME=value`, `export NAME=value`, or `unset NAME` per line.
Blank lines and comments are allowed. Use quotes for spaces and punctuation. Double quotes accept
`\n`, `\r`, `\t`, `\\`, `\"`, and `\$` escapes. Values are literal, including `$HOME` and command
substitution text inside quotes. Later entries for the same name take precedence.

```sh
complete-me env diff - <<'EOF'
export APP_LABEL="Development server"
APP_PROFILE=local
unset OLD_PROFILE
EOF
```

`complete-me env apply --yes - < .env.local` reads the same format from stdin. In Bash give the file with `<`,
not through a pipe: Bash runs each part of a pipe in a copy of the shell, and complete-me says so.

Bash and zsh change ordinary variables. One that is a list, a number or read-only in the shell is refused,
and then nothing is changed. What is applied and undone is the running session, in every shell.

## Project recipes

Save literal arguments in `.complete-me/recipes.json`. COMPLETE-ME finds the nearest file by
walking up from the working directory. Live lookups and the final command use the current working
directory.

```json
{
  "logs": ["docker", "compose", "logs", "-f", "{service}"],
  "switch": ["git", "switch", "{branch}"]
}
```

- `complete-me recipe list` lists available recipe names and their templates.
- `complete-me recipe show logs` shows the template and the order of its slots.
- `complete-me recipe expand logs worker` prints a shell-escaped command for review.

A slot occupies one argument and has a name such as `{service}`. Give it a literal value. Reusing
the same slot in a template reuses its value. After `complete-me recipe expand logs `, Tab calls the
existing Compose provider for service names. Other supported commands use their own live providers,
with the same scope and offline settings. For a slot without live matches, type the value yourself.
Once every slot has a value, **Alt+Shift+R** in fish, Bash, or zsh replaces the standalone recipe
invocation with the quoted command in the editor. Review it, then press Enter to run it.

## Calculator

Type an arithmetic expression ending in **=** and press **Tab**. The answer appears after
the equals sign: **2*34=** becomes **2*34=68**.

### Chains

A line can hold any number of steps. The number after each **=** is that step's answer and
the first operand of the next step. Tab right after **=** works out the step before it. Tab
after an operator, an opening parenthesis or a comma inserts the latest answer:

    2+4=⇥*⇥=⇥-5=⇥     →   2+4=6*6=36-5=31

A negative answer counts as one operand, so **2-5=-3^2=** is 9. Steps keep full precision
between them. You can also start a new expression after an answer by typing a space, for
example **2*34=68 (68/3)^2=**. **ans** is the latest answer, on the line or from an earlier
Tab in the same shell session.

### Receipt

Press **Enter** on a calculation line to print a numbered receipt instead of running the
line as a command. The line goes into shell history (unless it starts with a space), and
the prompt comes back empty:

    > 2+4=6*6=36-5=31
     1  2+4   = 6
     2  6*6   = 36
     3  36-5  = 31

If you edit an answer by hand, the receipt still shows the correct value and adds
**(line shows …)**. The chain continues from the number that is on the line. Enter only
takes over a line that is a complete calculation. A command such as **git config a=b**,
an assignment such as **FOO=1 cmd** or **x=5**, and any line the calculator cannot read
run as usual.

### Variables

- **name := expr** assigns inside a step and shows in the receipt: **x:=2+4=⇥*x=⇥** gives
  **x:=2+4=6*x=36**.
- At the start of a chain, **x=2+4=⇥** assigns too. A plain **x=5** stays a shell
  assignment.
- **;** separates statements, and **name=expr;** assigns: **rate=0.5; 10*rate=⇥** gives 5.
- Variables assigned on a line you submit with Enter stay available by bare name, such as
  **x+1=**, for the rest of that shell session. They never change shell variables.
- **$name** and **${name}** read a shell variable.
- **$(command)** and backticks read the first number a command prints. For example,
  **$(wc -l < notes.txt)/7=** works with **wc**, **awk**, **jq**, **pbpaste**, **curl** and any
  other command that prints a number. **$((…))** is plain arithmetic.

The shell resolves variables and runs commands itself, in your session with your functions.
That happens only when the rest of the line is a valid calculation. Each command runs once
per line: later Tabs and the receipt reuse the value from the first Tab, and a new line
(after Enter or Ctrl+C) runs it again. Fish has no backticks and uses **$(…)**.

### Standalone

    complete-me calc 'sqrt(144) + log(1000, 10)'
    complete-me calc 'round(sin(rad(90))) + hypot(3, 4)'
    complete-me calc --last 68 '(ans/3)^2'
    complete-me calc '10! / (3! * 7!)'
    complete-me calc --receipt 'x:=2+4=6*x=36-5=31'

The calculator uses double-precision arithmetic. Power accepts **^** or **\*\*** and binds
right-to-left. Division, modulo, and multiplication share precedence. Factorial binds before
power. Trig takes radians, with **rad(x)** and **deg(x)** for conversion. Constants include
**pi**, **tau**, and **e**. Scientific notation, square and cube roots, logarithms, rounding,
and two-argument min/max and hypotenuse are supported. The standalone command reports invalid,
undefined, or out-of-range results. Set **COMPLETE_ME_NO_CALC=1** before loading the shell
hooks to turn off calculator Tab and Enter handling.

## Links and macOS command coverage

A symbolic link to an executable and a hard link to it each get completions under the
name you type. A command reached through a link can have its own help and manual.
Dangling links, link loops, directories and files without an executable bit are skipped
during command discovery. In file argument slots, Tab offers hard-linked files and
symbolic links by name and can continue inside a linked directory.

For Apple tools, inspect the installed version with `complete-me show --quick security`.
For example, `security list-keychains -d` takes a preference domain, and
`security find-certificate -c` takes a name. `eslogger ex<Tab>` offers event names
from the Mac's own `/usr/bin/eslogger --list-events` output. `eslogger --format`
offers `json`; `--select` takes a path prefix on versions that advertise it.

Shell-native completions, manual pages, help output and script declarations supply
different kinds of information. Programs whose only documented argument is a file, such as `afinfo audiofile`,
get a file completion. Commands with no discoverable interface use ordinary shell completion. Runtime values such as account
objects or service identifiers need a provider. Bulk generation records the outcome
for each command in `~/.cache/complete-me/log/gen-all.tsv`.

A manual can also give the whole interface in its synopsis. For example,
`DevToolsSecurity -status` is a single option and `bspatch` takes three file
paths. For shell scripts such as `apachectl`, COMPLETE-ME reads the command
names from shell `case` arms, including scripts that save their arguments in
a variable before dispatching.
