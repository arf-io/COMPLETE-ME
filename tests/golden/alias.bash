# Created by complete-me: aliases and functions. Sourced from your rc file.
unalias gsw 2>/dev/null || true  # cm:gsw
gsw() { git switch "$@"; }  # cm:gsw
_complete_me_alias_register gsw git switch  # cm:gsw
unalias logs 2>/dev/null || true  # cm:logs
logs() { journalctl -u "$1" -f "${@:2}"; }  # cm:logs
_complete_me_alias_register logs journalctl -u  # cm:logs
unalias ls 2>/dev/null || true  # cm:ls
ls() { command ls -la "$@"; }  # cm:ls
_complete_me_alias_register ls ls -la  # cm:ls
