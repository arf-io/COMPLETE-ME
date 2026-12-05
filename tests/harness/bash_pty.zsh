# Drive a real interactive bash (readline, bash-completion if installed) in a pty:
#   zsh -f bash_pty.zsh RUNTIME 'line'
# Types the line, presses TAB twice, and prints one candidate per line. When readline inserts a
# single match instead of listing, prints "@@BUFFER<TAB>line" with the edited line.
zmodload zsh/zpty || exit 2
setopt extendedglob
rt=$1 line=$2
bash_bin=${CM_BASH:-$(command -v bash)}
rc=$(mktemp "${TMPDIR:-/tmp}/cm-bashrc.XXXXXX")
cat >"$rc" <<EOF
PS1='' PS2=''
set +o history
bind 'set show-all-if-ambiguous on' 'set completion-query-items 0' 'set page-completions off' \
     'set completion-display-width 0' 'set colored-stats off' 'set colored-completion-prefix off' \
     'set mark-directories on' 'set print-completions-horizontally off' 'set bell-style none' 2>/dev/null
if [[ -z \${CM_NO_BASH_COMPLETION-} ]]; then
    for f in /usr/share/bash-completion/bash_completion /usr/local/share/bash-completion/bash_completion \
        /opt/homebrew/share/bash-completion/bash_completion; do
        [[ -r \$f ]] && { source "\$f"; break; }
    done
fi
COMPLETE_ME_NO_PREGEN=1 COMPLETE_ME_NO_KEYS=1 source ${(q)rt}
bind -x '"\C-x\C-p": printf "\n@@BUF%s\t%s\n@@DO%s\n" FER "\$READLINE_LINE" NE; READLINE_LINE=""'
printf '@@RE%s\n' ADY
EOF
zpty b "$bash_bin" --noprofile --rcfile ${(q)rc} -i
local out
while zpty -r b out; do [[ $out == *@@READY* ]] && break; done
zpty -w -n b "$line"$'\t\t'
sleep ${CM_PTY_WAIT:-1.5}
zpty -w -n b $'\C-x\C-p'
local -a rows
while zpty -r b out; do
    out=${out//$'\r'/}
    out=${out//$'\e'\[[0-9;?]#[A-Za-z]/}
    [[ $out == *@@DONE* ]] && break
    rows+=("$out")
done
zpty -d b
rm -f "$rc"
local buf=""
for r in $rows; do
    [[ $r == *@@BUFFER$'\t'* ]] && buf=${r#*@@BUFFER$'\t'}
done
# Listing lines: everything between the echoed command line and the redrawn prompt.
for r in $rows; do
    r=${r%$'\n'}
    [[ -z ${r// /} || $r == *@@* || $r == *"$line"* ]] && continue
    for w in ${(s: :)r}; do print -r -- "$w"; done
done
[[ ${buf%% #} != "${line%% #}" ]] && print -r -- "@@BUFFER"$'\t'"$buf"
