//! A static inventory so empty runtimes do not look like missing providers.
use serde_json::json;

struct Slot {
    tool: &'static str,
    value: &'static str,
    example: &'static str,
    source: &'static str,
}

macro_rules! catalog {
    ($($tool:literal, $value:literal, $example:literal, $source:literal;)*) => {
        const SLOTS: &[Slot] = &[$(Slot { tool: $tool, value: $value, example: $example, source: $source },)*];
    };
}

catalog! {
    "eslogger", "Endpoint Security events", "eslogger ex", "Installed macOS event list";
    "git", "Config keys", "git config get user.", "Selected Git config and installed Git key catalog";
    "git", "Current config value", "git config set --global user.email ", "Selected Git config, for permitted preferences";
    "git", "Revisions and revision ranges", "git log trunk..fea", "Local heads, tags and remote-tracking refs";
    "git", "Revision option values", "git restore --source=fea", "Local heads, tags and remote-tracking refs";
    "git", "Paths in a revision", "git show HEAD:src/", "Local Git tree objects";
    "git", "Changed paths", "git add ", "Git index and working directory";
    "git", "Tracked paths", "git restore -- ", "Git index";
    "git", "Unmerged paths", "git restore --merge ", "Git index stages";
    "git", "Configured remotes", "git remote set-url ", "Repository remote names";
    "git", "Remote branches", "git fetch origin ", "Local remote-tracking refs";
    "git", "Worktrees", "git worktree remove ", "Registered worktrees";
    "git", "Stashes", "git stash pop ", "Local stash list";
    "git", "Submodules", "git submodule update -- ", "Paths in the selected .gitmodules";
    "docker", "Contexts", "docker --context=", "Local Docker CLI configuration";
    "docker", "Containers and images", "docker container inspect ", "Selected Docker Engine";
    "docker", "Networks and volumes", "docker inspect --type=network ", "Selected Docker Engine";
    "docker", "Mounted volumes", "docker run --mount=type=volume,source=", "Selected Docker Engine";
    "docker", "Filter values", "docker ps --filter=ancestor=", "Selected Docker Engine";
    "docker", "Current restart policy", "docker update worker --restart=", "One field from the selected container";
    "docker", "Plugins and Swarm objects", "docker service scale ", "Selected Docker Engine or Swarm manager";
    "docker", "Compose profiles", "docker compose --profile=", "Selected Compose project";
    "docker", "Compose services and service options", "docker compose up --scale=", "Selected Compose project";
    "podman", "Connections", "podman --connection=", "Local Podman CLI configuration";
    "podman", "Containers and images", "podman container inspect ", "Selected Podman runtime";
    "podman", "Networks and volumes", "podman network inspect ", "Selected Podman runtime";
    "podman", "Mounted volumes", "podman run --mount=type=volume,source=", "Selected Podman runtime";
    "podman", "Filter values", "podman pod ps --filter=name=", "Selected Podman runtime";
    "podman", "Pods and secret names", "podman run --pod=", "Selected Podman runtime";
    "podman", "Machines", "podman machine ssh ", "Local Podman machine configuration";
    "proxmox", "SSH node aliases", "proxmox ", "Configured complete-me/proxmox-hosts file";
    "proxmox", "Container and VM IDs", "proxmox lab-pve pct enter ", "pct list or qm list on the selected node";
    "proxmox", "Cluster guest IDs and routing", "proxmox lab qm terminal ", "Cluster resource inventory and configured node aliases";
    "proxmox", "Guest snapshots", "pct rollback 100 ", "Snapshot tree on the selected node";
    "proxmox", "Migration targets", "qm migrate 410 ", "Cluster node inventory";
    "proxmox", "Storage and volume IDs", "pvesm path local:", "Storage inventory on the selected node";
    "proxmox", "Backup guests and storage", "proxmox lab --node pve02 vzdump ", "Guests and configured backup storage on the selected node";
    "proxmox", "Restore archives, IDs and storage", "qmrestore vault:", "Backup content and restore storage on the selected node, plus cluster next ID";
    "zfs", "Datasets and snapshots", "zfs rollback tank/app@", "ZFS inventory on the selected node";
    "zfs", "Pools", "zpool status ", "Pool list on the selected node";
    "zfs", "Dataset-relative paths", "complete-me zfs-path tank/app logs/", "Mounted local filesystem";
    "kube", "Context and namespace", "kube prod ", "Kubeconfig and selected Kubernetes API";
    "kube", "Qualified pod and resource names", "kube prod @all logs ", "Selected cluster's namespaced resources";
    "aws", "AWS profile and region", "aws --profile=", "Local AWS CLI configuration and selected account";
    "aws", "EC2, EKS, ECS, Lambda, RDS, and S3 resources", "aws ec2 start-instances --instance-ids ", "Bounded inventory in the selected profile and region";
    "aws", "S3 object keys and common prefixes", "aws s3 cp s3://example-bucket/logs/", "One ListObjectsV2 page for the selected bucket and prefix";
    "cloud", "Vultr instances, regions, domains and clusters", "vultr-cli instance get ", "Selected Vultr CLI account";
    "cloud", "Lambda Cloud instances", "cm-cloud lambda instances ", "Lambda Cloud API";
    "cloud", "DreamHost DNS record names", "cm-cloud dreamhost records ", "DreamHost DNS API";
    "cloud", "Hugging Face repositories", "hf download ", "Local Hugging Face cache";
    "fido2-token", "Security keys", "fido2-token -I ", "The plain fido2-token -L, which asks for no PIN";
    "fido2-cred", "Security keys", "fido2-cred -M ", "The plain fido2-token -L, which asks for no PIN";
    "fido2-assert", "Security keys", "fido2-assert -G ", "The plain fido2-token -L, which asks for no PIN";
    "tmux", "Commands and aliases", "tmux att", "Installed tmux command list";
    "tmux", "Sessions, windows, panes and clients", "tmux attach -t ", "Selected tmux server";
    "log", "Predicate fields, operators and values", "log show --predicate ", "Installed log manual, running processes and a local catalog of names";
    "log", "Processes", "log stream --process ", "Running processes and a local catalog of names";
    "gh", "Pull request numbers", "gh pr view ", "GitHub API for the selected repository, cached for 20 seconds";
    "gh", "Issue numbers", "gh issue view ", "GitHub API for the selected repository, cached for 20 seconds";
    "just", "Recipes", "just ", "The selected justfile";
    "task", "Public tasks and aliases", "task ", "The selected Taskfile";
    "npm", "Scripts", "npm run ", "The project's package.json";
    "pnpm", "Scripts", "pnpm run ", "The project's package.json";
    "yarn", "Scripts", "yarn run ", "The project's package.json";
    "bun", "Scripts", "bun run ", "The project's package.json";
    "brew", "Installed formulae and casks", "brew upgrade ", "Local Homebrew inventory";
    "systemctl", "Units", "systemctl status ", "Selected systemd manager";
    "journalctl", "Units", "journalctl -u ", "Selected systemd manager";
    "zerotier-cli", "Joined network IDs", "zerotier-cli leave ", "The local ZeroTier node";
    "dd", "Devices, partition starts and sector sizes", "dd if=/dev/", "lsblk, on Linux";
    "hexdump", "Landmarks in the named file", "hexdump -C -s ", "The first 1 MiB of the file to the right of the cursor";
    "tcpdump", "Local interfaces", "tcpdump -i ", "The interfaces of this machine";
    "tshark", "Local interfaces, capture and display filter terms", "tshark -i ", "The interfaces of this machine and a fixed list of terms";
    "wireshark", "Local interfaces, capture and display filter terms", "wireshark -i ", "The interfaces of this machine and a fixed list of terms";
    "ip", "Local interfaces and route tables", "ip link show dev ", "The interfaces of this machine and the standard tables";
    "route", "Local interfaces", "route add dev ", "The interfaces of this machine";
    "nmap", "Output and information flags", "nmap -o", "A fixed list";
    "agents", "CLI commands and options", "codex exec ", "Bundled agent grammar and local agents.json";
    "agents", "Local session IDs and configured model names", "codex resume ", "Local session metadata and agents.json";
}

const LIMITS: &[(&str, &str, &str)] = &[
    ("git", "Credential-bearing and command-bearing config values", "protected"),
    ("git", "Refs that exist only on a remote server", "local-tracking-refs"),
    ("docker", "Paths or executables inside containers", "requires-execution-or-filesystem-access"),
    ("docker", "Registry-only image tags and buildx builder status", "requires-network-or-plugin-specific-lookup"),
    ("podman", "Paths or executables inside containers", "requires-execution-or-filesystem-access"),
    ("podman", "Registry-only image tags and custom plugin arguments", "requires-network-or-plugin-specific-lookup"),
    ("proxmox", "Guest IP metadata", "opt-in; one matching guest; configured LXC address or QEMU guest agent"),
    ("proxmox", "Cluster guests on nodes without an SSH mapping", "explicit-node-mapping"),
    ("zfs", "Remote paths within datasets", "local-mount-only"),
    ("kube", "Cross-namespace execution outside qualified resource commands", "explicit-namespace-required"),
    ("aws", "Resources outside the selected AWS profile and region", "explicit-scope"),
    ("fido2-token", "Relying parties, credential IDs and fingerprint templates", "needs-the-pin; name and history only"),
    ("agents", "Account-side models and remote agent sessions", "local-catalog-and-indexes"),
];

/// The row name for TOOL: several tools share the rows of their family.
fn family(tool: &str) -> &str {
    match tool {
        "pct" | "qm" | "pvesm" | "vzdump" | "qmrestore" => "proxmox",
        "zpool" | "zfs-path" => "zfs",
        "kubectl" => "kube",
        "docker-compose" => "docker",
        "cm-cloud" | "vultr-cli" | "hf" | "huggingface-cli" => "cloud",
        _ if super::agents::known(tool) => "agents",
        _ => tool,
    }
}

/// What `--coverage` takes, in the order of the table.
pub(super) fn names() -> Vec<String> {
    let mut found: Vec<String> = vec![];
    for name in SLOTS.iter().map(|slot| slot.tool).chain(super::PROVIDERS.iter().copied()) {
        if !found.iter().any(|known| known == name) {
            found.push(name.into());
        }
    }
    found
}

pub(super) fn run(args: &[String], structured: bool) -> i32 {
    let tool = match args {
        [] => None,
        // A tool with a spec has no family: its forms are listed by its own name.
        [tool] if crate::specs::lookup(tool).is_some() => Some(tool.as_str()),
        [tool] if SLOTS.iter().any(|slot| slot.tool == family(tool)) => Some(family(tool)),
        _ => {
            eprintln!("usage: complete-me live --coverage [--json] [PROVIDER]
providers: {}", names().join(" "));
            return 2;
        }
    };
    let slots = SLOTS.iter().filter(|slot| tool.is_none_or(|tool| slot.tool == tool));
    let limits = LIMITS.iter().filter(|(name, _, _)| tool.is_none_or(|tool| *name == tool));
    // What is known of each tool's operands. A tool without forms is not in the list: unknown.
    let forms: Vec<_> = crate::specs::all().into_iter()
        .filter(|(name, _, _)| tool.is_none_or(|tool| name == tool))
        .filter_map(|(name, origin, spec)| {
            let spec = spec.ok()?;
            let nodes = spec.walk();
            let nodes = nodes.iter().filter(|(_, node)| !node.forms.is_empty());
            let count: usize = nodes.clone().map(|(_, node)| node.forms.len()).sum();
            Some((name, origin, count, if nodes.clone().all(|(_, node)| node.operands_known()) { "known" } else { "unknown" }))
        }).collect();
    if structured {
        let slots: Vec<_> = slots.map(|slot| json!({
            "tool": slot.tool, "value": slot.value, "example": slot.example, "source": slot.source,
        })).collect();
        let limits: Vec<_> = limits.map(|(tool, value, status)| json!({
            "tool": tool, "value": value, "status": status,
        })).collect();
        println!("{}", json!({"slots": slots, "limits": limits, "forms": forms.iter().map(|(name, origin, count, operands)| json!({
            "tool": name, "origin": origin, "forms": count, "operands": operands,
        })).collect::<Vec<_>>(), "operands_without_forms": "unknown"}));
    } else {
        for slot in slots {
            println!("{}\t{}\t{}\t{}", slot.tool, slot.value, slot.example, slot.source);
        }
        println!("\nForms (the operands of any other tool are unknown)");
        for (name, origin, count, operands) in forms {
            println!("{name}\t{count} forms, {origin}\toperands {operands}");
        }
        println!("\nCoverage limits");
        for (tool, value, status) in limits {
            println!("{tool}\t{value}\t{status}");
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_is_in_the_table() {
        let missing: Vec<_> = super::super::PROVIDERS.iter().filter(|tool| !SLOTS.iter().any(|slot| slot.tool == family(tool))).collect();
        assert!(missing.is_empty(), "no row: {missing:?}");
    }

    #[test]
    fn every_example_is_for_a_tool_with_a_provider() {
        for slot in SLOTS {
            let tool = slot.example.split(' ').next().unwrap();
            assert!(super::super::has_provider(tool) || tool == "complete-me" || crate::specs::lookup(tool).is_some(), "{}", slot.example);
        }
    }
}
