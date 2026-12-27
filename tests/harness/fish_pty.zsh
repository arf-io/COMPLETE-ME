# Drive a real interactive fish in a pty:  zsh -f fish_pty.zsh RUNTIME 'line'
# Types the line and presses TAB (running COMPLETE-ME's Tab handler, which may generate
# completions), then prints what `complete -C` offers for the resulting command line as
# "candidate<TAB>description" lines, and the edited line as "@@BUFFER<TAB>line".
zmodload zsh/zpty || exit 2
rt=$1 line=$2
zpty f fish --no-config -i
zpty -w f "function fish_prompt; end; function fish_right_prompt; end; set -g fish_greeting ''; set -g complete_me_force 1; set -gx COMPLETE_ME_NO_FZF 1"
# fish before 4.1 has no search path without its configuration
zpty -w f 'set -q fish_complete_path[1]; or test -z "$__fish_data_dir"; or set -g fish_complete_path $__fish_data_dir/completions'
zpty -w f "source ${(q)rt}"
zpty -w f "function __cm_dump; for c in (complete -C (commandline | string collect)); printf '@@C\t%s\n' \$c; end; printf '@@BUF%s\t%s\n@@DO%s\n' FER (commandline | string collect) NE; commandline ''; end"
zpty -w f "bind ctrl-x,ctrl-p __cm_dump 2>/dev/null; or bind \cx\cp __cm_dump; printf '@@RE%s\n' ADY"
local out
while zpty -r f out; do [[ $out == *@@READY* ]] && break; done
zpty -w -n f "$line"$'\t'
sleep ${CM_PTY_WAIT:-2}
zpty -w -n f $'\C-x\C-p'
while zpty -r f out; do
    out=${out//$'\r'/}
    [[ $out == *@@DONE* ]] && break
    [[ $out == *@@C$'\t'* ]] && print -r -- "${${out#*@@C$'\t'}%$'\n'}"
    [[ $out == *@@BUFFER$'\t'* ]] && print -r -- "@@BUFFER"$'\t'"${${out#*@@BUFFER$'\t'}%$'\n'}"
done
zpty -d f
