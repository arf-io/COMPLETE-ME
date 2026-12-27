# Print what zsh would offer: zsh_capture.zsh RUNTIME 'left of cursor' ['right of cursor']
# Runs an interactive zsh in a pty with the runtime loaded, overrides compadd to print matches
# (group<TAB>match), presses TAB, and collects the output. With text right of the cursor, or with
# CM_TEST_BUFFER=1, the edited line follows as "BUFFER<TAB>line". The markers are split with '' so the
# terminal's echo of the command never looks like its output.
zmodload zsh/zpty || exit 2
rt=$1 left=$2 right=${3-}
export __CM_TEST_LEFT=$left __CM_TEST_RIGHT=$right
zpty z zsh -f -i
zpty -w z "PS1='' PROMPT_EOL_MARK=''; unsetopt zle_bracketed_paste 2>/dev/null"
zpty -w z "autoload -Uz compinit && compinit -i -D; [[ -r \$HISTFILE ]] && fc -R \$HISTFILE"
zpty -w z "COMPLETE_ME_NO_PLUGINS=1 source ${(q)rt}"
zpty -w z 'compadd() {
    if [[ ${@[1,(i)(-|--)]} == *-(O|A|D)\ * ]]; then builtin compadd "$@"; return; fi
    local -a __h; local __g=${${@[(r)cm-*]}:-native}
    builtin compadd -A __h "$@"
    (( $#__h )) && print -rl -- "@@${__g}"$'\''\t'\''${^__h}
    builtin compadd "$@"
}'
# Passed through the environment: typing a long line into the pty stalls it.
zpty -w z 'typeset -g __cm_test_left=$__CM_TEST_LEFT __cm_test_right=$__CM_TEST_RIGHT; unset __CM_TEST_LEFT __CM_TEST_RIGHT'
zpty -w z 'function __cm_test_tab {
    BUFFER="$__cm_test_left$__cm_test_right"
    CURSOR=${#__cm_test_left}
    zle expand-or-complete
    [[ -z "$__cm_test_right$CM_TEST_BUFFER" ]] || printf "\n@@BUF%s\t%s\n" FER "$BUFFER"
    print -r -- @@DO"NE"
    BUFFER=""
    zle redisplay
}'
zpty -w z "zle -N __cm_test_tab; bindkey '^I' __cm_test_tab; zstyle ':completion:*' menu no; print -r -- '@@RE''ADY'"
local out
while zpty -r z out; do [[ $out == *@@READY* ]] && break; done
zpty -w -n z $'\t'
while zpty -r z out; do
    [[ $out == *@@DONE* ]] && break
    [[ $out == *@@*$'\t'* ]] && print -r -- "${${out#*@@}%%$'\r'*}"
done
zpty -d z
