# COMPLETE-ME for zsh. Sourced from ~/.zshrc by install.sh (after compinit, or it runs compinit itself).
#
#   TAB on a command with no completion    generates one (safely), loads it, and completes
#   running a new command                  pre-generates its completion in the background
#   TAB in a grep/rg/sed pattern           regex building blocks and recipes, quoted
#   TAB in find                            -type/-size/-mtime… values, operators, -exec {} \; / +
#   TAB after ssh -o                       every ssh_config option, then its values
#   TAB after git clone / curl / cd …      the clipboard, when it holds a git URL / URL / path
#   TAB on arguments                       what you used at this position before (history), grouped
#   alt-r                                  live regex builder (fzf)
#   alt-x                                  explain the command line (find expressions, regexes, flags)
#   alt-j                                  snippet picker
#   ,for ,if ,fn ,sw ,findx … then space   snippet abbreviations (complete-me snippets list --shell zsh)
#   gray suggestions from history          zsh-autosuggestions, if installed (→ accepts); plus
#                                          zsh-syntax-highlighting, if installed
#
# Commands that already have completions keep them; the extras are added alongside.
# Opt out of parts: COMPLETE_ME_NO_KEYS=1, COMPLETE_ME_NO_ABBRS=1, COMPLETE_ME_NO_HISTORY=1,
# COMPLETE_ME_NO_CLIPBOARD=1, COMPLETE_ME_NO_PREGEN=1, COMPLETE_ME_NO_PLUGINS=1. Set them before this file.
# Unset, empty and 0 leave a part on. All settings: docs/settings.md.
[[ -o interactive || -n ${complete_me_force-} ]] || return 0
(( $+commands[complete-me] )) || return 0

if (( ! $+functions[compdef] )); then
    autoload -Uz compinit && compinit -i
fi

typeset -g _cm_zsh_cache="${XDG_CACHE_HOME:-$HOME/.cache}/complete-me/zsh"
typeset -g _cm_prev_default="${_comps[-default-]:-_default}"
[[ $_cm_prev_default == _complete_me_loader ]] && _cm_prev_default=_default

# ---------------------------------------------------------------- generate on miss

_complete_me_loader() {
    local cmd=${words[1]:t} f prog=${(Q)words[1]} by_path=
    # A program typed by its path (an app bundle tool) uses what was generated for its name.
    [[ $prog == '~/'* ]] && prog=$HOME/${prog#\~/}
    [[ $prog == */* && -f $prog && -x $prog ]] && by_path=1
    # The command hash can miss an executable created after the first Tab.
    if [[ $cmd == [A-Za-z0-9_][A-Za-z0-9_.+-]# ]] &&
        { [[ -n $by_path ]] || (( $+commands[$cmd] )) || whence -p -- "$cmd" >/dev/null; }; then
        f=$_cm_zsh_cache/$cmd.zsh
        if [[ ! -r $f && -z $by_path ]]; then
            complete-me gen --quick --quiet -- $cmd 2>/dev/null
            [[ -r $f ]] && { complete-me gen --quiet -- $cmd &>/dev/null &! }
        fi
        if [[ -r $f ]]; then
            source $f
            local fn=_complete_me_${cmd//[^A-Za-z0-9_]/_}
            if (( $+functions[$fn] )); then
                $fn "$@"
                return
            fi
        fi
    fi
    $_cm_prev_default "$@"
}
compdef _complete_me_loader -default-

# ---------------------------------------------------------------- wrappers zsh does not know

# zsh's own _sudo, _env, _nice, _timeout … hand the rest of the line to _normal. For wrappers
# without a zsh completion, find where the wrapped command starts (complete-me _effective --words)
# and do the same. In the wrapper's own options, its generated completion runs.
_cm_wrapper() {
    local -a eff
    eff=("${(@ps:\t:)$(command complete-me _effective --words -- "${(@)words[1,CURRENT-1]}" "$PREFIX$SUFFIX" 2>/dev/null)}")
    case $eff[1] in
        args)
            shift $(( eff[3] )) words
            (( CURRENT -= eff[3] ))
            _normal
            ;;
        command)
            shift $(( eff[2] )) words
            (( CURRENT -= eff[2] ))
            _normal
            ;;
        *) _complete_me_loader "$@" ;;
    esac
}
() {
    local w
    for w in pkexec gnohup unbuffer ccache rlwrap torsocks gnice gtime arch sandbox-exec taskpolicy flock xcrun \
        proxychains proxychains4 caffeinate-run; do
        (( $+_comps[$w] )) || compdef _cm_wrapper $w
    done
}

# ---------------------------------------------------------------- extras on every TAB

# A completer that runs before the usual ones. It adds its own groups (regex, find, ssh,
# clipboard, history) and returns 1 so the normal completion still runs, unless the slot is one
# only complete-me understands (a regex pattern, ssh -o values, find values), where it returns 0.
typeset -g _cm_next_paths= _cm_next_attached=
typeset -gA _cm_alias_words

# For a tool with forms the extras hold the whole answer, except files and folders: those are
# zsh's own to list, in the slot that _complete_me_extras found.
_complete_me_next_paths() {
    local ret=1
    [[ -z $_cm_next_attached ]] || compset -P "${(b)_cm_next_attached}"
    case $_cm_next_paths in
        files) _files && ret=0 ;;
        dirs) _files -/ && ret=0 ;;
    esac
    return ret
}

_complete_me_extras() {
    _cm_next_paths= _cm_next_attached=
    [[ $compstate[context] == command ]] || return 1
    (( CURRENT > 1 )) || return 1
    local -a flags=(--shell zsh --editor-input) rows
    [[ ${COMPLETE_ME_NO_CLIPBOARD:-0} != 0 ]] && flags+=(--no-clipboard)
    # While it completes, zsh takes the quotes of the word out of the line, and leaves the cursor
    # one short when there were two. A pattern with spaces would read as words of the line, so put
    # them back; where the word is not found as zsh describes it, the line goes as it is.
    local out left=$LBUFFER right=$RBUFFER word=$IPREFIX$PREFIX behind=$SUFFIX$ISUFFIX
    if [[ $compstate[quote] == [\'\"] ]]; then
        local line=$LBUFFER$RBUFFER
        local -i at
        for (( at = $#LBUFFER; at <= $#LBUFFER + 1; at++ )); do
            [[ $line[1,at] == *"$word" && $line[at+1,-1] == "$behind"* ]] || continue
            left=${line[1,at]%"$word"} right=${line[at+1,-1]#"$behind"}
            [[ $left == *"$compstate[quote]" ]] || left+=$compstate[quote]
            left+=$word right=$behind$QISUFFIX$right
            break
        done
    fi
    # The line has the alias, and complete-me knows only the tool: say what each stands for.
    local -A seen
    local -a todo=(${(z)left})
    while (( $#todo )); do
        word=$todo[1]; shift todo
        [[ -z ${seen[$word]-} && -n ${_cm_alias_words[$word]:-${aliases[$word]-}} ]] || continue
        seen[$word]=1
        flags+=(--alias "$word=${_cm_alias_words[$word]:-$aliases[$word]}")
        todo+=(${(z)${_cm_alias_words[$word]:-$aliases[$word]}})
    done
    if [[ ${COMPLETE_ME_NO_HISTORY:-0} == 0 ]]; then
        out=$({ printf '%s\0%s\0' "$left" "$right"; fc -lnr -500 2>/dev/null; } | command complete-me extras $flags --history 2>/dev/null)
    else
        out=$(printf '%s\0%s\0' "$left" "$right" | command complete-me extras $flags 2>/dev/null)
    fi
    rows=("${(@f)out}")
    local mode=${rows[1]%%$'\t'*} row g w d
    local in_word=0
    if [[ $mode == *-in-word ]]; then
        in_word=1
        mode=${mode%-in-word}
    fi
    [[ $mode == (files|dirs) ]] && _cm_next_paths=$mode
    for row in ${rows[2,-1]}; do
        case $row in
            attached$'\t'*) _cm_next_attached=${${row#*$'\t'}%$'\t'} ;;
            hint$'\t'*) compadd -x "${${${row#*$'\t'}%$'\t'}//\%/%%}" ;;
        esac
    done
    local -A label=(next 'what can come next' regex 'regex building blocks' pred 'log predicate' find 'find' ssh 'ssh options' live 'live values' clip 'from the clipboard'
        hist 'used here before' histopt 'given to this option before')
    local -a groups=(regex pred find ssh live clip histopt hist next)
    local added=0
    for g in $groups; do
        local -a ws=() ds=()
        for row in ${rows[2,-1]}; do
            [[ $row == $g$'\t'* ]] || continue
            w=${row#*$'\t'}; d=${w#*$'\t'}; w=${w%%$'\t'*}
            # inside an open quote zsh does the quoting: hand it the bare pattern
            [[ -n $compstate[quote] && ( $g == regex || $g == find ) ]] && w=${(Q)w}
            # a predicate keeps its inner "…": drop only the outer single quotes
            if [[ -n $compstate[quote] && $g == pred ]]; then
                w=${w#\'}; w=${w%\'}; w=${w//\'\\\'\'/\'}
            fi
            ws+=("$w")
            if [[ -n $d ]]; then printf -v d '%-28s  -- %s' "$w" "$d"; ds+=("$d"); else ds+=("$w"); fi
        done
        (( $#ws )) || continue
        # Inside a quote zsh would match the whole predicate as one word. What stands before the
        # last space is settled: only the piece behind it has to match, and is shown.
        local settled= before=$PREFIX ibefore=$IPREFIX
        if [[ -n $compstate[quote] && $g == pred ]]; then
            settled=${(M)PREFIX##* }
            [[ $compstate[quote] == \" ]] && settled=${settled//\\(#b)([\"\\\$\`])/$match[1]}
            if [[ -n $settled && ${#ws} == ${#${(M)ws:#${(b)settled}*}} ]] && compset -P '* '; then
                ws=("${(@)ws#${(b)settled}}")
                ds=("${(@)ds#${(b)settled}}")
            fi
        fi
        # history keeps its most-recent-first order (-V); regex and find words arrive quoted (-Q)
        local -a opts=(-U -l -X "%B${label[$g]}%b" -d ds)
        if [[ $g == hist* || $g == next ]]; then opts+=(-V "cm-$g"); else opts+=(-J "cm-$g"); fi
        [[ ( $g == regex || $g == pred || $g == find ) && -z $compstate[quote] ]] && opts+=(-Q)
        # -U leaves out what compset settled: hand it over, or a pick would delete the clauses before.
        [[ $PREFIX != $before ]] && opts+=(-i "$IPREFIX")
        if (( in_word )) || [[ $g == pred && -n $compstate[quote] ]]; then
            opts+=(-S '')
        elif [[ $g == ssh || $g == live ]]; then
            if [[ $RBUFFER == [[:space:]]* ]] || (( ${ws[(I)*[=/:]]} )); then
                opts+=(-S '')
            fi
        fi
        compadd "${opts[@]}" -a ws && added=1
        PREFIX=$before IPREFIX=$ibefore
    done
    [[ -n $_cm_next_paths ]] && return 1
    # A slot that can only be named: no other completer may fill it with files.
    [[ ${rows[2]-} == hint$'\t'* ]] && return 0
    [[ $mode == block || ( $mode == replace && $added == 1 ) ]] && return 0
    return 1
}

# Put the extras first in the completer list, keeping whatever the user configured.
() {
    local -a cs
    zstyle -a ':completion:*' completer cs || cs=(_complete _ignored)
    (( ${cs[(I)_complete_me_extras]} )) || zstyle ':completion:*' completer _complete_me_extras $cs
}

if (( ! $+functions[proxmox] && ! $+commands[proxmox] && ! $+aliases[proxmox] )); then
    function proxmox {
        command complete-me proxmox "$@"
    }
fi

if (( ! $+functions[kube] && ! $+commands[kube] && ! $+aliases[kube] )); then
    function kube {
        command complete-me kube "$@"
    }
fi
if (( ! $+functions[cm-cloud] && ! $+commands[cm-cloud] && ! $+aliases[cm-cloud] )); then
    function cm-cloud {
        command complete-me cloud "$@"
    }
fi

for _cm_sub in alias bash2fish bytes doctor env explain find forget func gen list live path recipe regex show snippets ssh-options; do
    _cm_short="cm-$_cm_sub"
    if (( ! $+functions[$_cm_short] && ! $+commands[$_cm_short] && ! $+aliases[$_cm_short] )); then
        alias "$_cm_short=complete-me $_cm_sub"
    fi
done
unset _cm_sub _cm_short
if (( ! $+functions[path-why] && ! $+commands[path-why] && ! $+aliases[path-why] )); then
    alias 'path-why=complete-me path why'
fi
if (( ! $+functions[zfs-path] && ! $+commands[zfs-path] && ! $+aliases[zfs-path] )); then
    function zfs-path {
        command complete-me zfs-path "$@"
    }
fi

# What only the shell itself can do: change its environment. complete-me reads the file and says what
# to do, as names and values that no shell parses.
typeset -ga _cm_env_undo
_cm_env_restore() {
    emulate -L zsh
    local __cm_failed=0
    while (( $# >= 3 )); do
        case $2 in
            absent) unset -v -- "$1" || __cm_failed=1 ;;
            exported) typeset -gx -- "$1=$3" || __cm_failed=1 ;;
            *) typeset -g +x -- "$1=$3" || __cm_failed=1 ;;
        esac
        shift 3
    done
    return $__cm_failed
}
_cm_env_apply() {
    emulate -L zsh
    local __cm_yes= __cm_text __cm_name __cm_kind __cm_answer
    local -i __cm_i
    [[ ${1-} != --yes ]] || { __cm_yes=1; shift }
    if (( $# != 1 )); then
        print -u2 -r -- 'usage: complete-me env apply [--yes] FILE|-'
        return 2
    fi
    if (( ZSH_SUBSHELL )); then
        print -u2 -r -- 'complete-me env apply: this is a copy of the shell, and the change would go with it. Give the file itself, or < FILE.'
        return 1
    fi
    local -a __cm_plan __cm_before
    __cm_text=$(command complete-me env _plan "$1") || return 1
    __cm_plan=("${(@0)__cm_text}")
    # What stands behind the last NUL is empty.
    [[ -n $__cm_plan[-1] ]] || __cm_plan[-1]=()
    [[ ${__cm_plan[-1]-} == ready ]] || return 1
    __cm_plan[-1]=()
    if (( ! $#__cm_plan )); then print -r -- 'No environment changes.'; return 0; fi
    for (( __cm_i = 1; __cm_i <= $#__cm_plan; __cm_i += 3 )); do
        __cm_name=$__cm_plan[__cm_i+1]
        __cm_kind=${(Pt)__cm_name}
        if [[ -n $__cm_kind && ( $__cm_kind != scalar* || $__cm_kind == *readonly* ) ]]; then
            print -u2 -r -- "complete-me env: $__cm_name is a list, a number or read-only here"
            return 1
        elif [[ -z $__cm_kind ]]; then __cm_before+=("$__cm_name" absent '')
        elif [[ $__cm_kind == *export* ]]; then __cm_before+=("$__cm_name" exported "${(P)__cm_name}")
        else __cm_before+=("$__cm_name" plain "${(P)__cm_name}")
        fi
        print -r -- "$__cm_plan[__cm_i] $__cm_name"
    done
    if [[ -z $__cm_yes ]]; then
        read -r "__cm_answer?Apply to this zsh session? [y/N] " </dev/tty || return 1
        [[ $__cm_answer == [yY] ]] || return 1
    fi
    for (( __cm_i = 1; __cm_i <= $#__cm_plan; __cm_i += 3 )); do
        __cm_name=$__cm_plan[__cm_i+1]
        if [[ $__cm_plan[__cm_i] == remove ]]; then unset -v -- "$__cm_name"; else typeset -gx -- "$__cm_name=$__cm_plan[__cm_i+2]"; fi || {
            _cm_env_restore "${(@)__cm_before}"
            print -u2 -r -- 'complete-me env: unable to apply environment changes'
            return 1
        }
    done
    _cm_env_undo=("${(@)__cm_before}")
}
_cm_env() {
    case ${1-} in
        apply) _cm_env_apply "${@:2}" ;;
        undo)
            if (( $# > 1 )); then print -u2 -r -- 'usage: complete-me env undo'; return 2; fi
            if (( ! $#_cm_env_undo )); then print -u2 -r -- 'complete-me env: no changes to undo'; return 1; fi
            _cm_env_restore "${(@)_cm_env_undo}" || return
            _cm_env_undo=()
            print -r -- 'Restored the previous environment.' ;;
        *) command complete-me env "$@" ;;
    esac
}
_cm_path_add() {
    local __cm_new
    __cm_new=$(command complete-me path _add "$@") || return
    [[ -z $__cm_new ]] || typeset -gx PATH="$__cm_new"
}

# complete-me writes the file, and the shell that is running has the new name at once. Without --shell it is
# for this shell; COMPLETE_ME_ALIAS_SHELL names another.
_cm_define() {
    local __cm_file="${XDG_CONFIG_HOME:-$HOME/.config}/complete-me/aliases.zsh" __cm_before= __cm_name __cm_rm=
    [[ ! -r $__cm_file ]] || __cm_before=$(<"$__cm_file")$'\n'
    COMPLETE_ME_ALIAS_SHELL=${COMPLETE_ME_ALIAS_SHELL:-zsh} command complete-me "$@" || return
    for __cm_name; do
        if [[ -z $__cm_rm ]]; then [[ $__cm_name != --rm ]] || __cm_rm=1; continue; fi
        [[ $__cm_before == *"# cm:$__cm_name"$'\n'* ]] || continue
        (( ! $+functions[$__cm_name] )) || unfunction -- "$__cm_name"
        unset "_comps[$__cm_name]" "_cm_alias_words[$__cm_name]"
    done
    [[ -n $__cm_rm || ! -r $__cm_file ]] || source "$__cm_file"
}

if (( ! $+functions[complete-me] )); then
    function complete-me {
        if [[ $# == 3 && $1 == path && $2 == why && $3 != -* ]]; then
            local kind file=
            kind=$(builtin whence -w -- "$3")
            kind=${kind##*: }
            if [[ $kind == command || $kind == hashed ]]; then
                file=$(builtin whence -- "$3")
            fi
            command complete-me path _why "$3" "$kind" "$file"
            return
        fi
        # Help is the program's own, also for what only the shell can do.
        if [[ ${1-} == (env|path) && ${@[-1]} == (--help|-h) ]]; then command complete-me "$@"; return; fi
        if [[ ${1-} == env ]]; then _cm_env "${@:2}"; return; fi
        if [[ ${1-} == path && ${2-} == add ]]; then _cm_path_add "${@:3}"; return; fi
        if [[ ${1-} == alias || ${1-} == func ]]; then _cm_define "$@"; return; fi
        if [[ ${1-} != doctor ]]; then
            command complete-me "$@"
            return
        fi
        shift
        local target binding=unbound handler=none spec
        local -a completers
        target=$(command complete-me doctor --target-only "$@") || return
        spec=$(bindkey '^I' 2>/dev/null)
        case $spec in
            (*' _complete_me_calc_tab') binding=complete-me ;;
            (*' expand-or-complete'|*' complete-word'|*' menu-complete')
                binding=native
                zstyle -a ':completion:*' completer completers
                (( ${completers[(I)_complete_me_extras]} )) && binding=complete-me ;;
            (*' undefined-key'|'') ;;
            (*) binding=custom ;;
        esac
        if [[ -n $target && $target != *$'\n'* ]]; then
            case ${_comps[$target]-} in
                (_complete_me_*) handler=generated ;;
                ('') [[ $binding == complete-me ]] && handler=loader ;;
                (*) handler=native ;;
            esac
        fi
        command complete-me doctor "$@" --shell=zsh --binding="$binding" --handler="$handler"
    }
fi

# ---------------------------------------------------------------- pre-generate for commands you run

_complete_me_pregen() {
    [[ ${COMPLETE_ME_NO_PREGEN:-0} != 0 ]] && return 0
    # Hooks run with the user's options; the name pattern below needs extended globbing.
    setopt localoptions extendedglob
    local -a cmds=(${${(z)1}[1]})
    # Pipelines, lists and wrappers: learn every command on the line (sudo log show | rg x).
    if [[ $1 == *[\|\;\&\(\)\`\{]* || -n ${(M)${cmds[1]:t}:#(${(j:|:)_cm_wrapper_names})} || $cmds[1] == [A-Za-z_]*=* ]]; then
        cmds=(${(f)"$(command complete-me _effective --all --line "$1" 2>/dev/null)"})
    fi
    local cmd
    for cmd in $cmds; do
        [[ $cmd == [A-Za-z0-9_][A-Za-z0-9_.+-]# ]] || continue
        (( $+_comps[$cmd] )) && continue
        (( $+commands[$cmd] )) || continue
        [[ -e $_cm_zsh_cache/$cmd.zsh ]] && continue
        { complete-me gen --quiet -- $cmd &>/dev/null &! }
    done
}
typeset -ga _cm_wrapper_names=(sudo doas pkexec env genv nice gnice nohup gnohup setsid unbuffer ccache
    caffeinate-run rlwrap entr torsocks time gtime timeout gtimeout caffeinate xargs gxargs command exec builtin
    noglob nocorrect arch sandbox-exec taskpolicy stdbuf gstdbuf watch chroot gchroot flock ionice xcrun dtruss
    strace ltrace proxychains proxychains4)
autoload -Uz add-zsh-hook && add-zsh-hook preexec _complete_me_pregen

# ---------------------------------------------------------------- keys: alt-r, alt-x, alt-j, ,snippets

_cm_insert() {   # insert $1 at the cursor; a % in it marks where the cursor goes
    local text=$1
    if [[ $text == *%* ]]; then
        LBUFFER+=${text%%\%*}
        RBUFFER=${text#*\%}$RBUFFER
    else
        LBUFFER+=$text
    fi
}

# alt-P: guided macOS log predicate builder (complete-me log-predicate).
_complete_me_log_builder() {
    local out kind text word
    zle -I
    out=$(complete-me log-predicate --shell zsh --line "$LBUFFER" </dev/tty) || { zle reset-prompt; return 0 }
    kind=${out%%$'\t'*} text=${out#*$'\t'}
    if [[ $kind == replace ]]; then
        word=${LBUFFER##*[[:space:]]\'}
        [[ $word == $LBUFFER ]] && word=${LBUFFER##*[[:space:]]}
        LBUFFER="${LBUFFER%$word}"
        LBUFFER="${LBUFFER%\'}$text"
    elif [[ $kind == insert ]]; then
        LBUFFER+=$text
    fi
    zle reset-prompt
}

_complete_me_regex_builder() {
    local q word
    zle -I
    q=$(complete-me regex build --shell zsh --line -- "$LBUFFER" </dev/tty) || { zle reset-prompt; return 0 }
    if [[ -n $q ]]; then
        if [[ -z ${BUFFER//[[:space:]]/} ]]; then
            BUFFER="rg $q "
            CURSOR=$#BUFFER
        else
            word=${LBUFFER##*[[:space:]]}
            LBUFFER="${LBUFFER%$word}$q"
        fi
    fi
    zle reset-prompt
}

_complete_me_explain() {
    [[ -n ${BUFFER//[[:space:]]/} ]] || return 0
    zle -I
    print
    complete-me explain --line "$BUFFER"
    zle reset-prompt
}

_complete_me_snippet() {
    local s
    zle -I
    s=$(complete-me snippets pick --shell zsh </dev/tty)
    [[ -n $s ]] && _cm_insert "$s"
    zle reset-prompt
}

_complete_me_recipe_edit() {
    local expanded
    [[ $BUFFER =~ '^[[:blank:]]*(complete-me[[:blank:]]+recipe|cm-recipe)[[:blank:]]' ]] || return 0
    expanded=$(builtin printf '%s' "$BUFFER" | command complete-me recipe _edit zsh) || return 0
    BUFFER="${BUFFER%%[![:blank:]]*}$expanded"
    CURSOR=$#BUFFER
}

_complete_me_calc_tab() {
    local REPLY
    if [[ $LBUFFER == *[=+*/%^\(,-] ]] && _cm_calc_run _calc-edit "$LBUFFER" "$RBUFFER"; then
        typeset -g _cm_calc_answer=${REPLY%%$'\t'*}
        LBUFFER+=${REPLY#*$'\t'}
        return 0
    fi
    zle "${_cm_calc_native[$KEYMAP]:-expand-or-complete}"
}

# Ask the calculator about LEFT/RIGHT (REPLY). When the line reads $vars or runs
# $(commands), the binary names them (exit 3); they are resolved here, each command once
# per line, and the question is asked again with the values.
typeset -ga _cm_calc_vars _cm_calc_ckeys _cm_calc_cvals
_cm_calc_run() {
    local -a args=("$1" "${_cm_calc_answer-}")
    local v row text st i
    for v in "${_cm_calc_vars[@]}"; do args+=(--var "$v"); done
    REPLY=$(builtin printf '%s\0%s\0' "$2" "$3" | command complete-me "${args[@]}" 2>/dev/null)
    st=$?
    if (( st == 3 )); then
        for row in "${(@f)REPLY}"; do
            text=${row#*$'\t'}
            case ${row%%$'\t'*} in
                var) [[ $text =~ '^[A-Za-z_][A-Za-z0-9_]*$' ]] || return 1
                     args+=(--sub "${(P)text-}") ;;
                cmd) i=${_cm_calc_ckeys[(Ie)$text]}
                     if (( ! i )); then
                         _cm_calc_ckeys+=("$text")
                         _cm_calc_cvals+=("$(eval "$text" </dev/null 2>/dev/null)")
                         i=${#_cm_calc_ckeys}
                     fi
                     args+=(--sub "${_cm_calc_cvals[i]}") ;;
                *) return 1 ;;
            esac
        done
        REPLY=$(builtin printf '%s\0%s\0' "$2" "$3" | command complete-me "${args[@]}" 2>/dev/null)
        st=$?
    fi
    return st
}

# Enter on a calculation line prints its receipt instead of running it.
_complete_me_calc_enter() {
    local REPLY line=$BUFFER row name keep v
    if [[ ${COMPLETE_ME_NO_CALC:-0} == 0 && $line == *=* && $line != *$'\n'* ]] \
        && [[ $line =~ '^[[:space:]]*[-+(0-9.$A-Za-z_]' ]] \
        && ! [[ $line =~ '^[[:space:]]*[A-Za-z_][A-Za-z0-9_.-]*[[:space:]]+[A-Za-z_./~]' ]] \
        && _cm_calc_run _calc-receipt "$line" "" && [[ -n $REPLY ]]; then
        _cm_calc_ckeys=() _cm_calc_cvals=()
        [[ $line == [[:space:]]* ]] || print -rs -- "$line"
        zle -I
        for row in "${(@f)REPLY}"; do
            case ${row%%$'\t'*} in
                ans) typeset -g _cm_calc_answer=${row#*$'\t'} ;;
                var) row=${row#*$'\t'}; name=${row%%$'\t'*}
                     keep=()
                     for v in "${_cm_calc_vars[@]}"; do [[ $v == $name=* ]] || keep+=("$v"); done
                     _cm_calc_vars=("${keep[@]}" "$name=${row#*$'\t'}") ;;
                r) print -r -- "${row#r$'\t'}" ;;
            esac
        done
        BUFFER=
        return 0
    fi
    _cm_calc_ckeys=() _cm_calc_cvals=()
    zle "${_cm_calc_enter_native[$KEYMAP]:-accept-line}"
}
if [[ ${COMPLETE_ME_NO_CALC:-0} == 0 ]]; then
    typeset -gA _cm_calc_native
    zle -N _complete_me_calc_tab
    for _cm_m in emacs viins main; do
        _cm_key=${${(z)"$(bindkey -M $_cm_m '^I' 2>/dev/null)"}[-1]}
        if [[ -n $_cm_key && $_cm_key != _complete_me_calc_tab && $_cm_key != undefined-key ]]; then
            _cm_calc_native[$_cm_m]=$_cm_key
        fi
    done
    for _cm_m in emacs viins main; do
        if [[ -n ${_cm_calc_native[$_cm_m]} ]]; then
            bindkey -M "$_cm_m" '^I' _complete_me_calc_tab
        fi
    done
    # Command output is reused only within the line it was typed on.
    _cm_calc_forget() { _cm_calc_ckeys=() _cm_calc_cvals=() }
    zle -N _cm_calc_forget
    autoload -Uz add-zle-hook-widget 2>/dev/null && add-zle-hook-widget line-init _cm_calc_forget
    # Enter: wrap whatever ^M runs now, so other plugins' accept-line wrappers still run.
    typeset -gA _cm_calc_enter_native
    zle -N _complete_me_calc_enter
    for _cm_m in emacs viins vicmd main; do
        _cm_key=${${(z)"$(bindkey -M $_cm_m '^M' 2>/dev/null)"}[-1]}
        if [[ -n $_cm_key && $_cm_key != _complete_me_calc_enter && $_cm_key != undefined-key ]]; then
            _cm_calc_enter_native[$_cm_m]=$_cm_key
            bindkey -M "$_cm_m" '^M' _complete_me_calc_enter
        fi
    done
    unset _cm_m _cm_key
fi

typeset -g _cm_space_widget=${${(z)"$(bindkey -M main ' ' 2>/dev/null)"}[-1]}
[[ $_cm_space_widget == _complete_me_space ]] || (( $+widgets[$_cm_space_widget] )) || _cm_space_widget=self-insert
[[ $_cm_space_widget == _complete_me_space ]] && _cm_space_widget=self-insert
_complete_me_space() {
    local name body
    if [[ $LBUFFER =~ '(^|[[:space:];|&(])(,[a-z]+)$' ]]; then
        name=$match[2]
        if body=$(complete-me snippets expand --shell zsh $name); then
            LBUFFER=${LBUFFER%$name}
            _cm_insert "$body"
            return 0
        fi
    fi
    zle $_cm_space_widget
}

if [[ ${COMPLETE_ME_NO_KEYS:-0} == 0 ]]; then
    setopt COMPLETE_IN_WORD
    zle -N _complete_me_regex_builder
    zle -N _complete_me_log_builder
    zle -N _complete_me_explain
    zle -N _complete_me_snippet
    zle -N _complete_me_recipe_edit
    for _cm_m in emacs viins; do
        bindkey -M $_cm_m '^[r' _complete_me_regex_builder
        bindkey -M $_cm_m '^[x' _complete_me_explain
        bindkey -M $_cm_m '^[j' _complete_me_snippet
        bindkey -M $_cm_m '^[R' _complete_me_recipe_edit
        bindkey -M $_cm_m '^[P' _complete_me_log_builder
        bindkey -M $_cm_m '^[^P' _complete_me_log_builder
    done
    if [[ ${COMPLETE_ME_NO_ABBRS:-0} == 0 ]]; then
        zle -N _complete_me_space
        for _cm_m in emacs viins; do bindkey -M $_cm_m ' ' _complete_me_space; done
        # don't expand inside a search
        bindkey -M isearch ' ' self-insert 2>/dev/null
    fi
    unset _cm_m
fi

# ---------------------------------------------------------------- aliases

# Aliases made with `complete-me alias … --shell zsh` complete like the command they wrap.
typeset -g _cm_aliases="${XDG_CONFIG_HOME:-$HOME/.config}/complete-me/aliases.zsh"
_complete_me_alias_register() {
    local name=$1
    shift
    # `ls` for `ls -l` completes as ls does.
    [[ $1 != $name ]] || return 0
    _cm_alias_words[$name]="${(j: :)${(@q)@}}"
    compdef _complete_me_alias_complete $name
}
_complete_me_alias_complete() {
    local -a stands=("${(@Q)${(z)_cm_alias_words[$words[1]]}}")
    (( $#stands )) || return 1
    words=("${(@)stands}" "${(@)words[2,-1]}")
    (( CURRENT += $#stands - 1 ))
    _normal
}
if [[ -r $_cm_aliases ]]; then
    source $_cm_aliases
    # Up to 3.2 the file named only the first word: `gsw() { git switch "$@"; }` and `compdef gsw=git`,
    # which zsh refuses for a tool that it has no completion for.
    () {
        emulate -L zsh -o extendedglob
        local line text=$(<$_cm_aliases)
        for line in "${(@f)text}"; do
            [[ $line == (#b)([A-Za-z0-9_.+-]##)'() { '(*)' "$@"; }  # cm:'* ]] || continue
            [[ -z ${_cm_alias_words[$match[1]]-} && $text == *"compdef $match[1]="* ]] || continue
            _complete_me_alias_register $match[1] "${(@Q)${(z)match[2]}}"
        done
    }
fi

# ---------------------------------------------------------------- the fish feel: suggestions + colours

# Gray, fish-style suggestions from history as you type (→ or End accepts), and command colouring.
# Loaded only if installed and not already loaded; syntax highlighting must come last, so it does.
if [[ ${COMPLETE_ME_NO_PLUGINS:-0} == 0 ]]; then
    () {
        local base f
        local -a roots=(/usr/share/zsh/plugins /usr/share /usr/local/share /opt/homebrew/share /home/linuxbrew/.linuxbrew/share
            ${HOMEBREW_PREFIX:+$HOMEBREW_PREFIX/share} ${XDG_DATA_HOME:-$HOME/.local/share}/zsh/plugins)
        if (( ! $+functions[_zsh_autosuggest_start] )); then
            for base in $roots; do
                f=$base/zsh-autosuggestions/zsh-autosuggestions.zsh
                if [[ -r $f ]]; then
                    typeset -ga ZSH_AUTOSUGGEST_STRATEGY
                    (( $#ZSH_AUTOSUGGEST_STRATEGY )) || ZSH_AUTOSUGGEST_STRATEGY=(history)
                    source $f
                    break
                fi
            done
        fi
        if (( ! $+functions[_zsh_highlight] )); then
            for base in $roots; do
                f=$base/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh
                [[ -r $f ]] && { source $f; break }
            done
        fi
    }
fi
true
