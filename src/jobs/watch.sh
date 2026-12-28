# Ends what LightLine started, once LightLine is gone: src/jobs/unix.rs.
# LightLine says on standard input, which the system closes when it ends, also
# by a crash or a forced kill:
#   + <session>  a program was started, which leads this session
#   = <session>  it has ended, but not all of its group
#   - <session>  nothing is left of it
trap '' HUP INT TERM QUIT
sessions=' '
left=' '
while read -r sign session; do
  case $sign in
    +) sessions="$sessions$session " ;;
    =) left="$left$session " ;;
    -) case $sessions in
         *" $session "*) sessions="${sessions%%" $session "*} ${sessions#*" $session "}" ;;
       esac
       case $left in
         *" $session "*) left="${left%%" $session "*} ${left#*" $session "}" ;;
       esac ;;
  esac
done
# A program with the number of one that has ended: the group is another's.
for session in $left; do
  if kill -0 "$session" 2>/dev/null; then
    sessions="${sessions%%" $session "*} ${sessions#*" $session "}"
  fi
done
# To every process group, and on Linux to what made groups of its own, as
# a shell does for its jobs. macOS has no /proc.
end() {
  for session in $sessions; do kill "-$1" "-$session"; done
  for stat in /proc/[0-9]*/stat; do
    read -r line < "$stat" || continue
    set -- "$1" ${line##*) }
    case $sessions in *" $5 "*) process=${stat#/proc/}; kill "-$1" "${process%/stat}" ;; esac
  done
}
[ -z "${sessions# }" ] && exit
end TERM
sleep 1
end KILL
