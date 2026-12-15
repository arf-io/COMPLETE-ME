# COMPLETE-ME adapter for scp: fish's own scp completions, with remote paths that start with ~.
#
# fish lists a remote directory with `ssh HOST ls -dp PREFIX*`. For a PREFIX such as ~/ or ~user/
# the remote shell expands the tilde and answers /home/user/..., and fish then drops every answer
# because none starts with the ~/ that was typed: `scp host:~/<Tab>` offered nothing.
# This file loads fish's scp completions (the first scp.fish on $fish_complete_path, else the one
# built into fish) and replaces only that listing step: a ~ prefix is listed from that home
# directory (cd ~ && ls -dp REST*) and the typed ~ part is put back in front of each answer.
# Any other prefix is listed exactly as fish does. If fish's file no longer has the listing step
# this expects, it is loaded unchanged.

function __complete_me_scp_remote_ls -d 'complete-me: list a remote scp path, keeping a typed ~'
    set -l prefix (__scp_remote_path_prefix)
    set -q prefix[1]; or set prefix ''
    set -l home ''
    set -l cd ''
    # host:~ and host:~user complete as host:~/ and host:~user/
    string match -qr -- '^~[^/]*$' "$prefix"; and set prefix "$prefix/"
    if string match -qr -- '^~[^/]*/' "$prefix"
        set -l head (string replace -r -- '/.*' '' "$prefix")
        set home "$head/"
        set cd "cd $head && "
        set prefix (string replace -r -- '^~[^/]*/' '' "$prefix")
        set -q prefix[1]; or set prefix ''
    end
    if $__fish_scp_sftp
        command ssh -p(__scp2ssh_port_number) -o "BatchMode yes" (__scp_remote_target) "$cd"command\ ls\ -dp\ "$prefix"\* 2>/dev/null
    else
        command ssh -p(__scp2ssh_port_number) -o "BatchMode yes" (__scp_remote_target) "$cd"command\ ls\ -dp\ (string unescape -- "$prefix")\* 2>/dev/null |
            string escape -n
    end | string replace -r -- '^' "$home"
end

function __complete_me_load_scp_completions -a adapter
    set -l source
    for directory in $fish_complete_path
        string match -q -- '*/fish/generated_completions' $directory; and continue
        test "$directory" = "$__complete_me_gen"; and continue
        set -l vendor "$directory/scp.fish"
        if test -r "$vendor"; and test (path resolve -- "$vendor") != (path resolve -- "$adapter")
            set source (string collect <"$vendor")
            break
        end
    end
    set -q source[1]; or set source (status get-file completions/scp.fish 2>/dev/null | string collect)
    set -q source[1]; or return
    # The listing step is the `if $__fish_scp_sftp ... end` block inside the remote-path completion.
    # The match may not cross a function definition, and the patch is kept only if every function
    # of the original is still defined in it; otherwise the file is loaded as it is.
    set -l patched (string replace -r -- '(?s)\n( *)if \$__fish_scp_sftp\n(?:(?!\n *function ).)*?\n\1end\n' '\n$1__complete_me_scp_remote_ls\n' "$source" | string collect)
    and test "$(string match -ar -- '(?m)^ *function \S+' "$source" | string join ' ')" = "$(string match -ar -- '(?m)^ *function \S+' "$patched" | string join ' ')"
    and set source $patched
    printf '%s\n' $source | source
end

__complete_me_load_scp_completions (status filename)
