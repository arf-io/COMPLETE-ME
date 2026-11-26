# Drive an interactive shell in an isolated tmux server and print the screen:
#   zsh -f tmux_keys.zsh 'SHELL COMMAND' 'SETUP LINE' KEY...
# KEY is TAB, ENTER, CTRL-C, or literal text. tmux renders the terminal, so the output is what a
# person would see, including anything a key binding prints.
sock=cm-keys-$$
tmux -L $sock -f /dev/null new-session -d -x 120 -y 40 "$1" || exit 2
trap 'tmux -L $sock kill-server 2>/dev/null' EXIT
sleep 1
tmux -L $sock send-keys -l -- "$2"; tmux -L $sock send-keys Enter
sleep 1
tmux -L $sock send-keys C-l
sleep 0.3
shift 2
for k in "$@"; do
    case $k in
        TAB) tmux -L $sock send-keys Tab ;;
        ENTER) tmux -L $sock send-keys Enter ;;
        CTRL-C) tmux -L $sock send-keys C-c ;;
        *) tmux -L $sock send-keys -l -- "$k" ;;
    esac
    sleep ${CM_KEY_WAIT:-0.4}
done
sleep 0.8
tmux -L $sock capture-pane -p
